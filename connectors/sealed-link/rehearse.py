"""One real central role and two installed plant links, using the shared smoke process/install tools."""
import argparse
import json
import os
from pathlib import Path
import runpy
import sys
import tomllib

HERE = Path(__file__).resolve().parent
LINK = runpy.run_path(str(HERE / 'simulate.py'))
SMOKE, ROOT, POLICY = LINK['SMOKE'], LINK['ROOT'], LINK['POLICY']


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--kills', type=int, default=POLICY['kill_cycles'])
    args = parser.parse_args()
    if not 1 <= args.kills <= POLICY['kill_cycles']:
        parser.error('kills must be between one and the fixture limit')
    suffix = '.exe' if os.name == 'nt' else ''
    binary = ROOT / 'target/debug' / ('kyubi' + suffix)
    evidence = SMOKE['STORAGE']['Evidence']()
    print('Disposable evidence: ' + str(evidence.path), flush=True)
    owned, plants = [], []
    passed = False
    try:
        central_directory = evidence.path / 'central-fixture'
        port = SMOKE['available_port']()
        central = LINK['start'](binary, central_directory, port)
        owned.append(central.child)
        source = tomllib.loads((ROOT / 'connectors/template-source/smoke.toml').read_text())['case'][1]
        destination = tomllib.loads((HERE / 'smoke.toml').read_text())['case'][0]
        for box in ['box-one', 'box-two']:
            work = evidence.path / box
            work.mkdir()
            state, config = work / 'state', work / 'channels.toml'
            config.write_text(SMOKE['CONFIG'](box, state))
            variables = dict(root=ROOT, python=sys.executable, suffix=suffix, binary=binary, work=work, state=state, config=config,
                             port=SMOKE['available_port'](), receipts=work / 'receipts.jsonl')
            SMOKE['start_simulator'](source, variables, owned)
            environment = dict(os.environ)
            def cli(*values, config=config, environment=environment):
                return SMOKE['command']([str(binary), '--config', str(config), *map(str, values)], env=environment)
            SMOKE['install'](source, variables, cli)
            site = 'plant-' + box.removeprefix('box-')
            central.enrol(config, work, site)
            environment['KYUBI_LINK_KEY'] = (work / 'box.key').read_text()
            selected = dict(destination, settings=central.settings(work, site))
            SMOKE['install'](selected, variables, cli)
            def start(config=config, work=work, environment=environment):
                child = SMOKE['Owned']([str(binary), '--config', str(config), 'run'], work / 'plant.log', env=environment)
                owned.append(child)
                SMOKE['wait'](lambda: SMOKE['POLICY']['collector_ready_line'] in child.path.read_text(errors='replace'), [child])
                return child
            plants.append(dict(box=box, site=site, cli=cli, start=start, child=start(), state=state))

        def sites():
            return central.call(dict(operation='sites', after=None, limit=len(plants)), '/v1/look', True)['items']

        def arrived():
            values = sites()
            return values if len(values) == len(plants) and all(value['head'] and value['head']['sequence'] >= SMOKE['POLICY']['minimum_values'] for value in values) else None

        SMOKE['wait'](arrived, [p['child'] for p in plants] + [central.child])
        print('Both sites: ' + ', '.join(v['site'] for v in sites()), flush=True)
        # Existing Owned.stop hard-kills its process tree. Reuse it for repeated crash recovery.
        for turn in range(args.kills):
            plant = plants[turn % len(plants)]
            before = {v['log']: v['head']['sequence'] for v in sites()}
            plant['child'].stop()
            print(f"Killed {plant['box']} and its installed link (cycle {turn + 1})", flush=True)
            central.child.stop()
            central = LINK['start'](binary, central_directory, port)
            owned.append(central.child)
            plant['child'] = plant['start']()
            SMOKE['wait'](lambda: all(v['head']['sequence'] > before[v['log']] for v in sites()), [central.child, *[p['child'] for p in plants]])
            print('Resumed both sites after central and plant hard kills', flush=True)
        for plant in plants:
            plant['child'].stop()
        # Wait for the surviving host sessions' confirmations before stopping them above; then
        # compare the durable source/copy evidence, not status counters or submitted request bodies.
        for plant in plants:
            local = json.loads(plant['cli']('sites'))['items'][0]
            remote = next(v for v in sites() if v['log'] == local['log'])
            # A hard-stopped source can have a durable unsent tail. Resume until its fixed head arrives.
            head = local['head']
            if remote['head'] != head:
                plant['child'] = plant['start']()
                SMOKE['wait'](lambda: next(v for v in sites() if v['log'] == local['log'])['head']['sequence'] >= head['sequence'], [plant['child'], central.child])
                plant['child'].stop()
            copy = central_directory / 'central/copies' / plant['box'] / 'raw'
            output = SMOKE['command']([str(binary), 'verify', '--log', str(copy)])
            print(plant['site'] + ': ' + output.strip().replace('\n', '; '), flush=True)
            events = [json.loads(line) for line in central.witness(plant['box'], 1).splitlines()]
            current = SMOKE['rows'](plant['cli'])
            current = [row for row in current if row['record'] <= head['sequence']]
            SMOKE['check_delivery'](destination, current, events)
            assert remote['site'] == local['site']
        passed = True
        print('PASS: two sites, verified copies, repeated central/plant kills and resumed delivery', flush=True)
    finally:
        for child in reversed(owned):
            child.stop()
        evidence.finish(passed)


if __name__ == '__main__':
    main()
