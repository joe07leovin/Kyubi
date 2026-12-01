"""Measure the existing 20,000-channel translation test through the shared resource meter."""
import argparse
import json
from pathlib import Path
import runpy
import subprocess
import time
from types import SimpleNamespace

ROOT = Path(__file__).resolve().parents[2]
runpy.run_path(str(ROOT / 'tools/python_runtime.py'))['ensure']()
import tomllib
import psutil


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, help='Already-built contract test executable')
    parser.add_argument('--output', type=Path, default=ROOT / 'target/translation-measure')
    args = parser.parse_args()
    executable = args.binary
    if executable is None:
        build = subprocess.run(['cargo', 'test', '-p', 'kyubi-clr', '--test', 'main',
                                '--no-run', '--message-format=json'], cwd=ROOT,
                               text=True, capture_output=True, check=True)
        artifacts = [json.loads(line) for line in build.stdout.splitlines()]
        executable = Path(next(a['executable'] for a in artifacts
                               if a.get('reason') == 'compiler-artifact'
                               and a['target']['name'] == 'main' and 'kyubi-clr' in a['package_id'] and a.get('executable')))
    policy = tomllib.loads((ROOT / 'tools/stress/settings.toml').read_text())
    meter_type = runpy.run_path(str(ROOT / 'tools/stress/measurement.py'))['Meter']
    args.output.mkdir(parents=True, exist_ok=True)
    meter = meter_type(psutil, policy, args.output)
    failure = None
    with (args.output / 'tests.log').open('w') as output:
        process = subprocess.Popen([str(executable.resolve()), '--exact',
                                    'contract::twenty_thousand_channels_compile_and_swap', '--nocapture'],
                                   cwd=ROOT, stdout=output, stderr=subprocess.STDOUT)
        deadline = time.monotonic() + policy['counting_seconds']
        try:
            while process.poll() is None:
                if time.monotonic() >= deadline:
                    raise RuntimeError('translation measurement exceeded the shared deadline')
                try:
                    meter.sample(SimpleNamespace(process=process), {})
                except psutil.NoSuchProcess:
                    break
                time.sleep(policy['poll_seconds'])
        except Exception as error:
            failure = str(error)
            process.kill()
        finally:
            code = process.wait()
    result = dict(exit_code=code, failure=failure, peaks=meter.peaks,
                  sampling_seconds=policy['poll_seconds'])
    (args.output / 'resources.json').write_text(json.dumps(result, indent=2) + '\n')
    print(json.dumps(result))
    if code or failure:
        raise SystemExit(1)


if __name__ == '__main__':
    main()
