"""Own an immutable CSV inbox; only this synthetic producer writes its files."""
import csv
import os
from pathlib import Path
import sys
import tempfile
import time
import tomllib

if __name__ == '__main__':
    policy = tomllib.loads(Path(__file__).with_name('policy.toml').read_text())
    folder = Path(sys.argv[1]).absolute() if len(sys.argv) > 1 else Path(tempfile.mkdtemp(prefix='kyubi-csv-fixture-'))
    folder.mkdir(parents=True, exist_ok=True)
    counter = 0
    def publish():
        global counter
        counter += 1
        name = f'part-{time.time_ns()}-{counter}.csv'
        pending = folder/(name+'.pending')
        with pending.open('x', newline='', encoding='utf-8') as output:
            writer = csv.writer(output)
            writer.writerow(['value', 'source_time_ms'])
            for row in range(1, policy["rows"]+1):
                value = counter*policy["rows"]+row
                writer.writerow([value, 1700000000000+value])
            output.flush()
            os.fsync(output.fileno())
        pending.rename(folder/name)
    publish()
    print('READY '+str(folder), flush=True)
    while True:
        time.sleep(policy["poll_ms"]/1000)
        publish()
