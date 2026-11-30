"""Independent context joins over the existing owned peer/receipt harness."""
import json
from pathlib import Path
import re
import runpy
import sqlite3
import tomllib


def verify(folder,real,layout,owner,port,receipts):
    selected=tomllib.loads(Path(layout).read_text(encoding='utf-8'))
    docs=Path(receipts).with_suffix('.documents.jsonl')
    point=next(t for t in selected['context'] if t['entity']=='point')
    if docs.exists():
        effective={}
        for body in map(json.loads,docs.read_text(encoding='utf-8').splitlines()):
            for row in body.get(point['document'],[]):
                key=(row[point['columns']['id']],row[point['columns']['version']]);prior=effective.get(key,{})
                if prior.get(point['columns']['valid_to']) is not None and row[point['columns']['valid_to']] is None:continue
                effective[key]=row
        assert len(effective)==2
        assert any(r[point['columns']['measure']]=='temperature' and r[point['columns']['valid_to']]==2000 for r in effective.values())
        assert any(r[point['columns']['measure']]=='pressure' and r[point['columns']['valid_to']] is None for r in effective.values())
        print('PASS: webhook carries closed and current context rows; replay preserves two meanings');return
    tables={t['entity']:t for t in selected['context']}
    # A reading is the row of the output's format (context/formats, crates/kyubi-sql-sink/rows.toml):
    # its columns by the part each holds, keyed by the record's log; its table named with the
    # format's version.
    root=Path(__file__).resolve().parents[3]
    rows=tomllib.loads((root/'crates/kyubi-sql-sink/rows.toml').read_text(encoding='utf-8'))
    profile=tomllib.loads((root/'context/formats/readable-row.toml').read_text(encoding='utf-8'))
    by_part={f['part']:f['name'] for f in profile['field'] if 'path' not in f}
    columns=dict(source_time=by_part['source_time'],observed_time=by_part['observed_time'],
                 point_identity=by_part['point_id'],
                 signed_value=next(f['name'] for f in profile['field'] if f['part']=='value' and f['type']=='i64'),
                 evidence_log=next(a['column'] for a in rows['audit'] if a['header']=='kyubi-log-genesis'))
    def table(entity):return tables[entity]['table'].replace('{table}','kyubi_evidence')
    def c(entity,role):return tables[entity]['columns'][role]
    reading=rows['table'].replace('{table}','kyubi_evidence').replace('{rows}',profile['tables']['readings']).replace('{version}',str(profile['version']))
    clock=f"COALESCE(r.{columns['source_time']},r.{columns['observed_time']})"
    def end(alias,entity):
        if tables[entity].get('existing') and tables[entity].get('history','append_only')=='append_only':
            return f"(SELECT MIN(n.{c(entity,'valid_from')}) FROM {table(entity)} n WHERE n.{c(entity,'id')}={alias}.{c(entity,'id')} AND n.{c(entity,'log')}={alias}.{c(entity,'log')} AND n.{c(entity,'valid_from')}>{alias}.{c(entity,'valid_from')})"
        return f"{alias}.{c(entity,'valid_to')}"
    def interval(alias,entity):return f"{clock}>={alias}.{c(entity,'valid_from')} AND ({end(alias,entity)} IS NULL OR {clock}<{end(alias,entity)})"
    query=(f"SELECT r.{columns['signed_value']} FROM {reading} r JOIN {table('point')} p ON r.{columns['point_identity']}=p.{c('point','id')} AND r.{columns['evidence_log']}=p.{c('point','log')} AND {interval('p','point')} "
           f"JOIN {table('asset')} a ON p.{c('point','asset')}=a.{c('asset','id')} AND p.{c('point','log')}=a.{c('asset','log')} AND {interval('a','asset')} "
           f"JOIN {table('part')} part ON part.{c('part','child')}=a.{c('asset','id')} AND part.{c('part','log')}=a.{c('asset','log')} AND {interval('part','part')} "
           f"JOIN {table('asset')} line ON part.{c('part','parent')}=line.{c('asset','id')} AND part.{c('part','log')}=line.{c('asset','log')} AND {interval('line','asset')} "
           f"WHERE p.{c('point','measure')}='temperature' AND line.{c('asset','label')}='2' AND line.{c('asset','level')}='line'")
    queries=[(query,21),(f"SELECT COUNT(*) FROM {table('point')}",2),
             (f"SELECT COUNT(*) FROM {table('point')} p WHERE {c('point','valid_from')}=1000 AND {end('p','point')}=2000 AND {c('point','measure')}='temperature'",1),
             (f"SELECT COUNT(*) FROM {table('point')} WHERE {c('point','valid_from')}=2000 AND {c('point','valid_to')} IS NULL AND {c('point','measure')}='pressure'",1)]
    if real:
        spec=tomllib.loads((folder/'smoke-server.toml').read_text(encoding='utf-8'))
        observe=runpy.run_path(str(Path(__file__).with_name('container.py')))['query']
        def execute(sql):
            command=list(spec['observe']);command[-1]=spec.get('query_prefix','')+sql
            return observe({**spec,'context_query':command},owner,port,'context_query')
    else:
        connection=sqlite3.connect(Path(receipts).with_suffix('.projection.sqlite'))
        def execute(sql):return '\n'.join(str(r[0]) for r in connection.execute(sql))
    for sql,expected in queries:
        result=execute(sql)
        scalars=re.findall(r'^[ \t]*(-?[0-9]+)[ \t\r]*$',result,re.M)
        assert scalars==[str(expected)],f'context query failed: {sql}: {result}'
    print(query)
    print('PASS: line 2 temperature join returns 21; unsure 99 and remapped 22 are absent')
    print('PASS: old point 1000..2000; new point 2000..open; replay keeps exactly two meanings')
    if not real:connection.close()
