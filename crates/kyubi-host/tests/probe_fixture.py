"""Owned health-probe fixture: stdout, exit, hang and cancellation, no product behavior."""
import argparse
import json
import os
from pathlib import Path
import sys
import time

parser = argparse.ArgumentParser()
parser.add_argument('mode')
parser.add_argument('--config', type=Path, required=True)
args = parser.parse_args()
settings = json.loads(args.config.read_text(encoding='utf-8'))
pid = Path(settings['pid_file'])
temporary = pid.with_suffix('.tmp')
temporary.write_text(str(os.getpid()), encoding='ascii')
os.replace(temporary, pid)
answer = dict(phase='running', at_ms=2000, instance=9)
if args.mode == 'large':
    answer['padding'] = 'x' * settings['padding_bytes']
    print(json.dumps(answer), flush=True)
elif args.mode == 'oversize':
    sys.stdout.write('x' * (settings['output_bytes'] + 1))
    sys.stdout.flush()
    time.sleep(settings['linger_seconds'])
elif args.mode == 'hang':
    time.sleep(settings['linger_seconds'])
elif args.mode == 'bad':
    print('not-json-PROBE-FIXTURE-SECRET', flush=True)
elif args.mode == 'exit':
    print(json.dumps(answer), flush=True)
    raise SystemExit(7)
else:
    raise SystemExit('unknown fixture mode')
