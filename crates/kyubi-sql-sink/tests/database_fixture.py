"""Shared independent SQL/catalog fixture for the sink suite and wire simulators."""
import json
import re
import sqlite3
import sys


class Database:
    def __init__(self, path, plan, layout, base, site_only=False):
        self.connection = sqlite3.connect(path, isolation_level=None)
        self.plan, self.layout, self.base = plan, layout, base
        self.site_only = site_only
        # The names the layout gives current tables and the point register.
        current = (layout.get('derive') or {}).get('current') or {}
        self.current_pattern = '|'.join(
            re.escape(t).replace(re.escape('{table}'), re.escape(base)).replace(re.escape('{entity}'), r'\w+').replace(re.escape('{shape}'), r'\w+')
            for t in (current.get('table'), current.get('register')) if t) or '(?!)'
        # Current tables and the point register, as the destination created them.
        self.current_names = set()
        self.update = False
        self.fail = None
        self.names = {}
        for table in layout.get('context', []):
            name = table['table'].replace('{table}', base)
            columns = {physical: plan['types'][table['types'][role]] for role, physical in table['columns'].items()}
            self.create(name, columns, [table['columns'][k] for k in table['keys']])
        columns = {c['name']: plan['types'].get(c.get('sql_type', c['type']), 'TEXT') for c in layout['column']}
        self.create(layout['table'].replace('{table}', base), columns,
                    [next(c['name'] for c in layout['column'] if c['field'] == field) for field in ('evidence_log', 'evidence_position')])
        if plan.get('evidence_columns'):
            self.create(base, {c: plan['types'][t] for c, t in plan['evidence_columns'].items()}, ['log_id', 'position'])

    def create(self, name, columns, keys):
        self.names[name] = columns
        # SQLite accepts the fixture's PostgreSQL types and keeps their declared widths.
        def declaration(kind):
            if '(MAX)' in kind.upper():
                base=kind.removesuffix(' NOT NULL')
                return '"'+base+'"'+(' NOT NULL' if kind.endswith(' NOT NULL') else '')
            return kind
        self.connection.execute('CREATE TABLE IF NOT EXISTS ' + name + ' (' + ','.join(n+' '+declaration(t) for n,t in columns.items()) + ', PRIMARY KEY('+','.join(keys)+'))')

    def prepare_context(self, sql):
        template=self.plan.get('context_prepare')
        if not template:return False
        pattern=re.escape(template)
        for key,match in [('context_table','[A-Za-z_][A-Za-z_0-9]*'),('context_definitions','.+?'),('context_keys','.+?')]:
            token=re.escape('{'+key+'}')
            pattern=pattern.replace(token,'(?P<'+key+'>'+match+')',1).replace(token,'(?P='+key+')')
        found=re.fullmatch(pattern,sql)
        if not found:return False
        if self.site_only:raise PermissionError('site account has no CREATE permission')
        if self.connection.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?",(found['context_table'],)).fetchone():return True
        fields=found['context_definitions']
        for kind in self.plan['types'].values():
            if '(MAX)' in kind.upper():fields=re.sub(r'(?<![A-Za-z_])'+re.escape(kind)+r'(?![A-Za-z_])',lambda _: '"'+kind+'"',fields)
        self.connection.execute('CREATE TABLE IF NOT EXISTS '+found['context_table']+' ('+fields+',PRIMARY KEY('+found['context_keys']+'))')
        return True

    def template(self, kind, sql, keys):
        """The bindings when `sql` is the plan's `kind` statement, else None."""
        templates = self.plan.get(kind) or []
        for template in ([templates] if isinstance(templates, str) else templates):
            pattern = re.escape(template)
            for key, match in keys:
                token = re.escape('{'+key+'}')
                pattern = pattern.replace(token, '(?P<'+key+'>'+match+')', 1).replace(token, '(?P='+key+')')
            found = re.fullmatch(pattern, sql, re.S)
            if found:
                return found
        return None

    def prepare_current(self, sql):
        """Current tables and the point register, foreign keys kept (SQLite reads them as written)."""
        name = '[A-Za-z_][A-Za-z_0-9]*'
        found = self.template('context_current_prepare', sql, [('current_table', name), ('current_definitions', '.+?'), ('current_keys', '.+?'), ('current_references', '.*?')])
        if not found or not re.fullmatch(self.current_pattern, found['current_table']):
            return False
        if self.site_only:
            raise PermissionError('site account has no CREATE permission')
        self.current_names.add(found['current_table'].upper())
        # SQLite keeps declared types as written, but not MySQL's column options or SQL Server's MAX.
        fields = re.sub(r' (?:CHARACTER SET|COLLATE) \w+', '', found['current_definitions'])
        for kind in sorted(set(self.plan['types'].values())):
            if '(MAX)' in kind.upper():
                fields = re.sub(r'(?<![A-Za-z_])'+re.escape(kind)+r'(?![A-Za-z_])', lambda _: '"'+kind+'"', fields)
        self.connection.execute('CREATE TABLE IF NOT EXISTS '+found['current_table']+' ('+fields+', PRIMARY KEY('+found['current_keys']+')'+found['current_references']+')')
        return True

    def current_statement(self, sql):
        """Whether `sql` is one of the dialect's current-table, view or readings-key statements."""
        name = '[A-Za-z_][A-Za-z_0-9]*'
        keys = [('readings', name), ('name', name), ('columns', '[A-Za-z_0-9,]+'), ('target', name), ('target_columns', '[A-Za-z_0-9,]+')]
        current = self.template('context_current_prepare', sql, [('current_table', name), ('current_definitions', '.+?'), ('current_keys', '.+?'), ('current_references', '.*?')])
        return bool(
            (current and re.fullmatch(self.current_pattern, current['current_table']))
            or self.template('context_kind_view', sql, [('view', name), ('current_table', name), ('column', name), ('kind', "'[^']*'")])
            or self.template('context_readings_reference', sql, keys)
            or self.template('context_readings_reference_exists', sql, keys))

    def execute(self, sql, params=()):
        name = '[A-Za-z_][A-Za-z_0-9]*'
        if self.prepare_current(sql):
            return None
        view = self.template('context_kind_view', sql, [('view', name), ('current_table', name), ('column', name), ('kind', "'[^']*'")])
        if view:
            if self.site_only:
                raise PermissionError('site account has no CREATE permission')
            self.connection.execute('DROP VIEW IF EXISTS '+view['view'])
            self.connection.execute('CREATE VIEW '+view['view']+' AS SELECT * FROM '+view['current_table']+' WHERE '+view['column']+'='+view['kind'])
            return None
        keys = [('readings', name), ('name', name), ('columns', '[A-Za-z_0-9,]+'), ('target', name), ('target_columns', '[A-Za-z_0-9,]+')]
        if self.template('context_readings_reference_exists', sql, keys):
            return '0'
        if self.template('context_readings_reference', sql, keys):
            # SQLite cannot add a key to a table that exists; the dialect's statement is accepted.
            if self.site_only:
                raise PermissionError('site account has no ALTER permission')
            return None
        for kind in ('catalog_tables', 'catalog_columns', 'readings_catalog_columns', 'catalog_keys', 'update_permission'):
            template = self.plan.get(kind)
            if not template:
                continue
            pattern = re.escape(template).replace(re.escape('{table_name}'), r"(?P<name>\$\d+|\?|@P\d+|'(?:[^']|'')*')")
            match = re.fullmatch(pattern, sql)
            if not match:
                continue
            if kind == 'catalog_tables':
                return json.dumps([r[0] for r in self.connection.execute("SELECT name FROM sqlite_master WHERE type='table'")])
            token = match.group('name')
            name = token[1:-1].replace("''", "'") if token.startswith("'") else params[0]
            if kind == 'update_permission':
                return '1' if self.update else '0'
            if not re.fullmatch('[A-Za-z_][A-Za-z_0-9]*', name):
                return '[]'
            if kind == 'catalog_columns':
                return json.dumps([dict(name=r[1], type=r[2]) for r in self.connection.execute('PRAGMA table_info('+name+')')])
            if kind == 'readings_catalog_columns':
                return json.dumps([dict(name=r[1], type=r[2], nullable=not r[3]) for r in self.connection.execute('PRAGMA table_info('+name+')')])
            keys = []
            for index in self.connection.execute('PRAGMA index_list('+name+')').fetchall():
                if index[2] and not index[4]:
                    keys.append([r[2] for r in self.connection.execute('PRAGMA index_info('+index[1]+')')])
            return json.dumps(keys)
        if self.site_only and sql.upper().startswith(('CREATE', 'ALTER', 'DROP', 'DELETE')):
            raise PermissionError('site account has INSERT/SELECT only; CREATE/ALTER/DROP/DELETE refused')
        if self.site_only and not self.update and sql.upper().startswith('UPDATE'):
            raise PermissionError('site account has no UPDATE permission')
        if sql.upper().startswith('SET '):
            return None
        if self.fail:
            raise RuntimeError(self.fail)
        bound = {str(i+1): value for i,value in enumerate(params)} if params and self.plan["values"].get("placeholder")=="$" else params
        result = self.connection.execute(sql, bound)
        row = result.fetchone()
        return None if row is None or row[0] is None else str(row[0])


def serve():
    init = json.loads(sys.stdin.readline())
    database = Database(':memory:', init['plan'], init['layout'], init['base'])
    for sql in init.get('seed', []):
        database.connection.execute(sql)
    database.site_only = True
    for line in sys.stdin:
        request = json.loads(line)
        try:
            if 'admin' in request:
                result = database.connection.execute(request['admin']).fetchone()
                value = None if result is None else str(result[0])
            else:
                value = database.execute(request['sql'], request.get('params', []))
            print(json.dumps(dict(value=value)), flush=True)
        except Exception as error:
            print(json.dumps(dict(error=str(error), code='23514' if isinstance(error, sqlite3.IntegrityError) else 'fixture')), flush=True)


if __name__ == '__main__':
    serve()
