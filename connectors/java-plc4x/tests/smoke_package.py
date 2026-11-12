"""Emit an exact disposable package from the installed local JVM and jar."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
ROOT = Path(__file__).resolve().parents[3]
jar = ROOT / 'connectors/java-plc4x/target/kyubi-plc4x-java-0.1.0.jar'
request = ''.join(json.dumps(dict(version=3, request_id=index, operation=dict(kind=kind))) + '\n'
                  for index, kind in enumerate(('describe', 'close'), 1))
reply = subprocess.run(['java', '-jar', str(jar), '--request-bytes', '65536', '--reply-bytes', '65536', '--json-depth', '32'],
                       input=request, text=True, capture_output=True, check=True, timeout=30)
with tempfile.TemporaryDirectory(prefix='kyubi-describe-') as folder:
    describe = Path(folder) / 'describe.json'
    describe.write_text(reply.stdout.splitlines()[0], encoding='utf-8')
    subprocess.run([sys.executable, str(ROOT / 'connectors/java-plc4x/package.py'),
                    '--jar', str(jar), '--describe', str(describe), '--out', sys.argv[1]], check=True)
