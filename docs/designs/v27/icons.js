// Minimal single-colour adapter icons. In Kyubi these come from each package as data
// (an SVG path in the package manifest); none are baked into the web code.
const ICONS = {
  broker: '<circle cx="8" cy="8" r="2"/><path d="M3.5 3.5a6.4 6.4 0 0 0 0 9M12.5 3.5a6.4 6.4 0 0 1 0 9"/>',
  opcua: '<path d="M8 1.8l5.4 3.1v6.2L8 14.2l-5.4-3.1V4.9z"/><circle cx="8" cy="8" r="1.6"/>',
  modbus: '<rect x="2" y="5" width="3.4" height="6"/><rect x="6.3" y="5" width="3.4" height="6"/><rect x="10.6" y="5" width="3.4" height="6"/>',
  file: '<path d="M4 2h5l3 3v9H4z"/><path d="M9 2v3h3"/>',
  log: '<path d="M3 3h10v3H3zM3 6v7h10V6"/><path d="M6 9h4"/>',
  database: '<ellipse cx="8" cy="4" rx="5" ry="2"/><path d="M3 4v8c0 1.1 2.2 2 5 2s5-.9 5-2V4M3 8c0 1.1 2.2 2 5 2s5-.9 5-2"/>',
  webhook: '<path d="M6 4a2.5 2.5 0 1 1 3 2.4L7 10"/><circle cx="5" cy="11.5" r="1.8"/><path d="M9.5 9.5h3.5"/><circle cx="12" cy="11.5" r="1.8"/>',
  stream: '<path d="M2 4h9M4 8h10M2 12h9"/>',
  vault: '<rect x="2.5" y="3" width="11" height="10" rx="1"/><circle cx="8" cy="8" r="2.2"/><path d="M8 5.8V4.6M10.2 8h1.2"/>',
  plc: '<rect x="3" y="2.5" width="10" height="11" rx="1"/><path d="M5.5 5.5h5M5.5 8h5M5.5 10.5h2"/>',
  enip: '<circle cx="4" cy="8" r="1.6"/><circle cx="12" cy="4" r="1.6"/><circle cx="12" cy="12" r="1.6"/><path d="M5.5 7.3l5-2.6M5.5 8.7l5 2.6"/>',
  bacnet: '<path d="M2.5 7.5L8 3l5.5 4.5V13h-11z"/><path d="M6 13V9.5h4V13"/>',
  dnp3: '<path d="M8 2v12M3 5h10M4 11h8"/>',
  mtconnect: '<circle cx="8" cy="8" r="5.5"/><path d="M8 4.5V8l2.5 1.5"/>',
  http: '<circle cx="8" cy="8" r="5.5"/><path d="M2.5 8h11M8 2.5c2 2 2 9 0 11M8 2.5c-2 2-2 9 0 11"/>',
  telegraf: '<path d="M2 12l4-4 3 3 5-6"/><path d="M11 5h3v3"/>',
  upload: '<path d="M8 11V3M5 6l3-3 3 3"/><path d="M3 11v2h10v-2"/>',
  site: '<path d="M2 13V6l6-4 6 4v7"/><path d="M6 13V9h4v4"/>',
};
document.querySelectorAll('[data-icon]').forEach((el) => {
  el.innerHTML = '<svg class="i" viewBox="0 0 16 16">' + ICONS[el.dataset.icon] + '</svg>';
});
// Wires: one arrow per adapter, so each carries its own state (flowing, stale, down) and rate.
function wires() {
  document.querySelectorAll('.bus').forEach((bus) => {
    const hub = bus.querySelector('.hub').getBoundingClientRect();
    bus.querySelectorAll('.wire').forEach((w) => {
      const wb = w.getBoundingClientRect();
      const into = w.dataset.side === 'in';
      const ends = [...bus.querySelectorAll((into ? '.in' : '.out') + ' .end[data-state]')];
      const n = ends.length, top = hub.top + 24 - wb.top, span = hub.height - 48;
      let out = '';
      ends.forEach((e, i) => {
        const r = e.getBoundingClientRect();
        const y1 = r.top + r.height / 2 - wb.top;
        const y2 = n === 1 ? hub.top + hub.height / 2 - wb.top : top + (span * i) / (n - 1);
        const x = into ? 22 + i * 6 : wb.width - 22 - i * 6;
        const st = e.dataset.state;
        const d = into
          ? `M0 ${y1}H${x}V${y2}H${wb.width - 2}M${wb.width - 6} ${y2 - 3}l4 3-4 3`
          : `M2 ${y2}H${x}V${y1}H${wb.width - 2}M${wb.width - 6} ${y1 - 3}l4 3-4 3`;
        out += `<path class="${st}" d="${d}"/>`;
        if (st === 'down') {
          const cx = into ? x / 2 : (x + wb.width) / 2;
          out += `<path class="down" style="stroke-dasharray:none" d="M${cx - 3} ${y1 - 3}l6 6M${cx + 3} ${y1 - 3}l-6 6"/>`;
        }
      });
      w.innerHTML = `<svg viewBox="0 0 ${wb.width} ${wb.height}">${out}</svg>`;
    });
  });
}
wires();
const theme = new URLSearchParams(location.search).get('theme');
if (theme) document.documentElement.dataset.theme = theme;
