import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { runInNewContext } from 'node:vm';

// Run against a generated synthetic proof set. Advance the display clock without
// publishing another sample, then resume and verify every retained reading.
const folder = process.argv[2];
assert.ok(folder, 'Pass the generated FUXA proof set directory');
const site = JSON.parse(await readFile(join(folder, 'site.json'), 'utf8'));
const script = await readFile(join(folder, 'freshness.js'), 'utf8');
const signals = site.machines.flatMap(machine => machine.signals.map(signal => signal.key));
assert.ok(signals.length > 0);
const tags = new Map();
const displayTags = new Set([
    ...signals.flatMap(key => ['age_' + key, 'dim_' + key]),
    ...site.machines.map(machine => 'dim_' + machine.xid),
]);
const start = Date.UTC(2026, 0, 1);
let now = start;
async function sample() {
    await runInNewContext('(async () => {' + script + '\n})()', {
        Date: { now: () => now, parse: Date.parse },
        $getTag: id => tags.get(id),
        $setTag: (id, value) => {
            assert.ok(displayTags.has(id), 'Only generated local display tags may change');
            tags.set(id, value);
        },
    });
}
function check(age, dim) {
    for (const key of signals) {
        assert.equal(tags.get('age_' + key), age);
        assert.equal(tags.get('dim_' + key), dim);
    }
    for (const machine of site.machines) assert.equal(tags.get('dim_' + machine.xid), dim);
}
await sample();
check('Awaiting reading', 1);
for (const key of signals) tags.set('stamp_' + key, new Date(start).toISOString());
await sample();
check('Updated 0 s ago', 0);
now += site.stale_seconds * 1000 - 1000;
await sample();
check('Updated ' + (site.stale_seconds - 1) + ' s ago', 0);
now += 1000;
await sample();
check('Stale: ' + site.stale_seconds + ' s ago', 1);
for (const key of signals) tags.set('stamp_' + key, new Date(now).toISOString());
await sample();
check('Updated 0 s ago', 0);
const selected = signals[0];
for (const stamp of ['unreadable', new Date(now + 1000).toISOString()]) {
    tags.set('stamp_' + selected, stamp);
    await sample();
    for (const key of signals) {
        assert.equal(tags.get('age_' + key), key === selected ? 'Awaiting reading' : 'Updated 0 s ago');
        assert.equal(tags.get('dim_' + key), Number(key === selected));
    }
    for (const machine of site.machines) {
        const affected = machine.signals.some(signal => signal.key === selected);
        assert.equal(tags.get('dim_' + machine.xid), Number(affected));
    }
}
tags.set('stamp_' + selected, new Date(now).toISOString());
await sample();
check('Updated 0 s ago', 0);
console.log('Verified missing, fresh, stale and resumed readings for ' + signals.length + ' signals.');
