const machines = [
{{#each process_machines as m}}  {id: {{json m.xid}}, signals: [{{#each m.signals as s}}{{json s.key}}{{#if s_more}},{{/if}}{{/each}}]}{{#if m_more}},{{/if}}
{{/each}}];
const now = Date.now();
async function display(id, value) {
    if ($getTag(id) !== value) {
        await $setTag(id, value);
    }
}
for (const machine of machines) {
    let dimMachine = false;
    for (const signal of machine.signals) {
        const stamp = $getTag('stamp_' + signal);
        // The source time as the output writes it: milliseconds, or RFC 3339 text.
        const time = typeof stamp === 'number' ? stamp : typeof stamp === 'string' ? Date.parse(stamp) : NaN;
        const seconds = Math.floor((now - time) / 1000);
        const valid = Number.isFinite(seconds) && seconds >= 0;
        const stale = !valid || seconds >= {{num values.stale_seconds}};
        const age = valid ? (stale ? 'Stale: ' : 'Updated ') + seconds + ' s ago' : 'Awaiting reading';
        await display('age_' + signal, age);
        await display('dim_' + signal, Number(stale));
        dimMachine = dimMachine || stale;
    }
    await display('dim_' + machine.id, Number(dimMachine));
}
