"""Owned loopback receipt store and lifecycle; protocol codecs stay in each package."""
import asyncio
import contextvars
import json
import os
from pathlib import Path
import re
import sys
import sqlite3
import tomllib
import runpy


READER = contextvars.ContextVar('reader')
TRACE = []  # the fixture folder; tracing is on while it holds 'trace.on'
PLACEHOLDER = {'$': r'\$(\d+)', '@P': r'@P(\d+)', '?': r'\?'}


def literal(value):
    """Simulator only: a received parameter as SQL text for the receipt store's parser."""
    if value is None:
        return 'NULL'
    return "'" + str(value).replace("'", "''") + "'"


def bind(query, params, style):
    """Fill placeholders of the received template; record what arrived as text and as values."""
    if TRACE and (TRACE[0] / 'trace.on').exists():
        with open(TRACE[0] / 'trace.jsonl', 'a', encoding='utf-8') as trace:
            trace.write(json.dumps(dict(sql=query, params=params)) + '\n')
    order = iter(params)
    def value(match):
        return literal(next(order) if style == '?' else params[int(match.group(1))-1])
    return re.sub(PLACEHOLDER[style], value, query)

class Store:
    def __init__(self, receipts, control, plan_file=None):
        self.path = Path(receipts)
        self.control = Path(control) if control else None
        TRACE.append(self.path.parent)
        layout=tomllib.loads(Path(os.environ.get('KYUBI_FIXTURE_LAYOUT',Path(__file__).resolve().parents[1]/'layouts/default.toml')).read_text())
        # The format's row tables (crates/kyubi-sql-sink/rows.toml): one per table it names, under
        # the evidence table's name with the format's version.
        self.readable_table=r'KYUBI_EVIDENCE_[A-Z_]+_V[0-9]+'
        self.projection=None
        self.context_tables={t['table'].replace('{table}','kyubi_evidence').upper() for t in layout.get('context',[])}
        self.database=None
        if self.context_tables:
            plan_file=os.environ.get('KYUBI_FIXTURE_SQL',plan_file)
            if plan_file and Path(plan_file).exists():
                plan=tomllib.loads(Path(plan_file).read_text());plan=plan.get('sql',plan)
                Database=runpy.run_path(str(Path(__file__).with_name('database_fixture.py')))['Database']
                self.database=Database(str(self.path.with_suffix('.projection.sqlite')),plan,layout,'kyubi_evidence',layout.get('existing',False))
                self.projection=self.database.connection
                if os.environ.get("KYUBI_FIXTURE_SEED"):
                    self.projection.executescript(Path(os.environ["KYUBI_FIXTURE_SEED"]).read_text())
        self.rows = {}
        self.readings = {}
        if self.path.exists():
            for line in self.path.read_text().splitlines():
                row = json.loads(line)
                self.rows[(row['log'], row['sequence'])] = row['evidence']
        self.lock = asyncio.Lock()

    async def commit(self, staged):
        while self.control and self.control.exists() and self.control.read_text().strip() == 'blocked':
            if READER.get().at_eof():
                raise ConnectionResetError('client disconnected before commit')
            await asyncio.sleep(0.01)
        async with self.lock:
            for key, evidence in staged.items():
                if key in self.rows and self.rows[key] != evidence:
                    raise ValueError('conflicting replay')
            fresh = [(key, value) for key, value in staged.items() if key not in self.rows]
            if fresh:
                with self.path.open('a', encoding='utf-8') as output:
                    for (log, seq), evidence in fresh:
                        output.write(json.dumps(dict(log=log, sequence=seq, evidence=evidence))+'\n')
                    output.flush()
                    os.fsync(output.fileno())
                self.rows.update(staged)
        if self.projection:self.projection.commit()
        if self.control and self.control.exists() and self.control.read_text().strip() == 'drop-ack':
            self.control.write_text('ready')
            raise ConnectionResetError('receipt committed; confirmation lost')

    async def query(self, text, staged):
        upper = text.upper()
        if self.database and re.search(r'CREATE TABLE (?:IF NOT EXISTS )?'+self.readable_table+r'\b', upper):
            # A row table of the format: the dialect's types (utf8mb4 text, NVARCHAR(MAX)) are
            # not SQLite's; the projection keeps its columns and key, untyped.
            found=re.search(r'CREATE TABLE (?:IF NOT EXISTS )?('+self.readable_table+r')\b', upper)
            name=found.group(1)
            body=text[text.index('(',found.end())+1:text.rindex(')')]
            parts,depth,cell=[],0,''
            for ch in body:
                depth+=(ch=='(')-(ch==')')
                if ch==',' and depth==0:parts.append(cell.strip());cell=''
                else:cell+=ch
            parts.append(cell.strip())
            columns=[p.split()[0] for p in parts if not p.upper().startswith('PRIMARY KEY')]
            keys=next(p[p.index('(')+1:p.rindex(')')] for p in parts if p.upper().startswith('PRIMARY KEY'))
            self.projection.execute('CREATE TABLE IF NOT EXISTS '+name+' ('+','.join(columns)+', PRIMARY KEY('+keys+'))')
            return None
        if self.database and self.database.current_statement(text):
            return self.database.execute(text)
        if self.database and self.database.prepare_context(text):return None
        if self.projection and upper.startswith(('INSERT','UPDATE','DELETE')) and any(re.search(r'\b'+re.escape(name)+r'\b',upper) for name in self.database.current_names):
            self.projection.execute(re.sub(r"\bN'", "'",text));return None
        if self.database and upper.startswith('SELECT COUNT(*)'):
            return self.database.execute(text)
        if self.database and any(text.startswith(template.split('{table_name}')[0]) for key,template in self.database.plan.items() if key in ('catalog_tables','catalog_columns','catalog_keys','update_permission')):
            return self.database.execute(text)
        if self.projection and upper.startswith(('INSERT','UPDATE')) and any(re.search(r'\b'+re.escape(name)+r'\b',upper) for name in self.context_tables):
            self.projection.execute(re.sub(r"\bN'", "'",text));return None

        if upper.startswith(('BEGIN', 'START TRANSACTION', 'SET XACT_ABORT')):
            staged.clear()
            if self.projection:self.projection.execute('BEGIN')
        elif upper.startswith('COMMIT'):
            await self.commit(staged)
            staged.clear()
        elif 'ROLLBACK' in upper:
            staged.clear()
            if self.projection:self.projection.rollback()
        elif upper.startswith(('INSERT', 'IF NOT EXISTS')) and re.search(r'INSERT INTO '+self.readable_table+r'\b', upper):
            match = re.search(r"VALUES \((?:N)?'([0-9a-f]+)',(?:N)?'([0-9]+)',(.+)\)", text, re.S)
            if not match:
                raise ValueError('unsupported readable insert')
            log, seq, values = match.groups()
            table=re.search(r'INSERT INTO ('+self.readable_table+r')\b', upper).group(1)
            self.readings.setdefault((table,log,int(seq)), values)
            if self.projection:
                projected=text[text.upper().index('INSERT INTO'):]
                projected=re.sub(r' ON (?:DUPLICATE KEY UPDATE|CONFLICT).*$', '',projected,flags=re.I)
                projected=re.sub(r"\bN'", "'",projected).replace('INSERT INTO','INSERT OR IGNORE INTO',1)
                self.projection.execute(projected)
        elif upper.startswith(('INSERT', 'IF NOT EXISTS')):
            match = re.search(r"VALUES \((?:N)?'([0-9a-f]+)',(?:N)?'([0-9]+)','([0-9a-f]+)'(?:,|\))", text)
            if not match:
                raise ValueError('unsupported insert')
            log, seq, evidence = match.groups()
            key = (log, int(seq))
            staged.setdefault(key, self.rows.get(key, evidence))
        elif upper.startswith('SELECT EVIDENCE'):
            match = re.search(r"log_id='([0-9a-f]+)' AND position='([0-9]+)'", text)
            if not match:
                raise ValueError('unsupported select')
            log, seq = match.groups()
            return staged.get((log, int(seq)), self.rows.get((log, int(seq))))
        elif self.database and upper.startswith('CREATE TABLE'):
            self.database.execute(text)
        elif not upper.startswith(('CREATE TABLE', 'IF OBJECT_ID', 'SET ', 'SELECT @@')):
            raise ValueError('unsupported SQL')
        return None


async def serve(handler, script):
    policy = tomllib.loads(Path(script).with_name('policy.toml').read_text())
    port, receipts = int(sys.argv[1]), sys.argv[2]
    control = sys.argv[3] if len(sys.argv) > 3 else None
    version = sys.argv[4] if len(sys.argv) > 4 else policy['fixture_version']
    profile = Path(script).with_name("sql.toml")
    if not profile.exists():profile=Path(script).with_name("profile.toml")
    store = Store(receipts, control, str(profile))
    async def connection(reader, writer):
        try:
            READER.set(reader)
            await handler(reader, writer, store, version, policy['frame_bytes'])
        except (EOFError, ConnectionError, asyncio.IncompleteReadError, ValueError):
            pass
        finally:
            writer.close()
            await writer.wait_closed()
    server = await asyncio.start_server(connection, '127.0.0.1', port, limit=policy['frame_bytes'])
    print(f'READY 127.0.0.1:{server.sockets[0].getsockname()[1]}', flush=True)
    async with server:
        await server.serve_forever()
