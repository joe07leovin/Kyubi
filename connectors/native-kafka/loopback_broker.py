"""Loopback broker and independent observer, without Docker: the mock cluster built into the
Kafka client library, with the evidence and context topics made as an operator makes them."""
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
SUFFIX = '.exe' if sys.platform == 'win32' else ''

# Optional third argument: the build profile of the broker and observer ("debug" by default).
# Capacity cases use "release" so the test rig is never slower than the product it measures.
owner, receipts, *profile = sys.argv[1:]
EXAMPLES = ROOT / 'target' / (profile[0] if profile else 'debug') / 'examples'
broker = subprocess.Popen([str(EXAMPLES / ('kafka_loopback_broker' + SUFFIX))],
                          stdout=subprocess.PIPE, text=True)
ready = broker.stdout.readline().strip()
if not ready.startswith('READY '):
    raise RuntimeError('loopback broker did not become ready')
brokers = ready.split(' ', 1)[1]
print('Loopback broker at ' + brokers + '; starting independent consumer', flush=True)
consumer = subprocess.Popen([str(EXAMPLES / ('kafka_smoke_consumer' + SUFFIX)), brokers, owner, receipts],
                            stdout=subprocess.PIPE, text=True)
if consumer.stdout.readline().strip() != 'READY':
    raise RuntimeError('independent consumer did not become ready')
print('READY brokers=' + brokers, flush=True)
consumer.wait()
raise RuntimeError('independent consumer ended')
