"""Data-driven profile peer over the existing wire codecs and receipt store."""
import asyncio
import base64
import json
import os
from pathlib import Path
import re
import runpy
import sys
import tomllib
from urllib.parse import urlsplit,parse_qs
ROOT=Path(__file__).resolve().parents[3]
COMMON=runpy.run_path(str(Path(__file__).with_name('simulator.py')))
HTTP=runpy.run_path(str(ROOT/'connectors/native-webhook/simulator_http.py'))


def main():
    folder=Path(sys.argv.pop(1));profile=tomllib.loads((folder/'profile.toml').read_text());policy=tomllib.loads((folder/'policy.toml').read_text());plan=profile['sql']
    def schema(sql):
        for template in plan['prepare']:
            pattern=re.sub(r'\\\{[a-z_]+\\\}',lambda _:'.+?',re.escape(template))
            if re.fullmatch(pattern,sql):return True
        return False
    original=COMMON['Store']
    class Store(original):
        async def query(self,text,staged):
            if text==plan['version_query']:return sys.argv[4] if len(sys.argv)>4 else policy['fixture_version']
            if schema(text):return None
            result=await super().query(text,staged)
            if not plan.get('begin') and staged:
                await self.commit(staged);staged.clear()
            return result
    COMMON['serve'].__globals__['Store']=Store
    layout=tomllib.loads(Path(os.environ.get('KYUBI_FIXTURE_LAYOUT',ROOT/'crates/kyubi-sql-sink/layouts/default.toml')).read_text())
    identity={c['field']:c['name'] for c in layout['column']}
    if 'http' in plan:

        async def handle(reader,writer,store,version,limit):
            method,target,headers,body=await HTTP['request'](reader,limit)
            action=store.control.read_text().strip() if store.control and store.control.exists() else ''
            if action in ('reject','redirect'):
                await HTTP['reply'](writer,503 if action=='reject' else 307);return
            secret=os.environ.get('KYUBI_FIXTURE_TOKEN',policy['fixture_password'])
            authorization='Basic '+base64.b64encode((policy['fixture_username']+':'+secret).encode()).decode()
            if method!='POST' or headers.get('authorization')!=authorization:
                await HTTP['reply'](writer,401);return
            query=parse_qs(urlsplit(target).query).get('query',[''])[0]
            if query==plan['version_query']:
                await HTTP['reply'](writer,200,(version+'\n').encode());return
            if schema(query):await HTTP['reply'](writer,200);return
            if query.startswith('SELECT evidence'):
                match=re.search(re.escape(identity['evidence_log'])+r"='([a-f0-9]+)' AND "+re.escape(identity['evidence_position'])+r"=([0-9]+)",query)
                if not match:raise ValueError('unsupported readback')
                value=store.rows.get((match[1],int(match[2])))
                await HTTP['reply'](writer,200,(value+'\n').encode() if value else b'');return
            if query.startswith('INSERT INTO'):
                for line in body.splitlines():
                    row=json.loads(line);key=(row[identity['evidence_log']],int(row[identity['evidence_position']]));await store.commit({key:row['evidence']});store.readings.setdefault(key,row)
                await HTTP['reply'](writer,200);return
            await HTTP['reply'](writer,400)
    else:
        codec=runpy.run_path(str(ROOT/'connectors'/profile['base']/'simulate.py'))
        # The base codec binds values with its own copy of the shared helpers; share the trace switch.
        codec['COMMON']['bind'].__globals__['TRACE']=COMMON['bind'].__globals__['TRACE']
        handle=codec['handle']
    asyncio.run(COMMON['serve'](HTTP['keep_alive'](handle),folder/'fixture'))

if __name__=='__main__':main()
