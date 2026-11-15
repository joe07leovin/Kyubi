"""Loopback broker and independent observer, without Docker: the mock cluster built into the
Kafka client library, with the evidence and context topics made as an operator makes them."""
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
EXAMPLES = ROOT / 'target/debug/examples'
SUFFIX = '.exe' if sys.platform == 'win32' else ''

owner, receipts = sys.argv[1:]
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
