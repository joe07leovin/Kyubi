// Site › Health: what the health guard watches on this box (each watch's latest level and since
// when), what it paused or slowed and when, newest first. Everything shown is what the guard
// sealed in its own log; a watch it cannot measure says so and is never shown as healthy.
import { usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import type { GuardView } from '../../api/types';
import { Age } from '../../components/Age';
import { EmptyState } from '../../components/EmptyState';
import { StatusBadge, type Tone } from '../../components/StatusBadge';
import { Table } from '../../components/Table';
import { en } from '../../strings/en';

const h = en.health;
const TONES: Readonly<Record<string, Tone>> = { ok: 'ok', attention: 'warn', short: 'fault' };

export function Health() {
  const [state] = usePoll((client, signal) => client.guard(signal), 'guard');
  return <Show state={state}>{(view, at) => <HealthBody view={view} at={at} />}</Show>;
}

function HealthBody({ view, at }: { readonly view: GuardView; readonly at: number }) {
  if (!view.running) {
    return <EmptyState text={h.notRunning} />;
  }
  return <>
    <section aria-labelledby="health-watches">
      <h2 id="health-watches" className="caption">{h.watches}</h2>
      <Table
        density="compact"
        caption={h.watches}
        rows={view.watches}
        rowKey={(w) => w.watch}
        columns={[
          { key: 'watch', header: h.columns.watch, cell: (w) => h.watch(w.watch) },
          { key: 'level', header: h.columns.level, cell: (w) => <StatusBadge tone={TONES[w.said] ?? 'none'} label={w.said} /> },
          { key: 'measured', header: h.columns.measured, align: 'end', cell: (w) => (w.measured === null ? null : <span className="figure">{h.measured(w.watch, w.measured)}</span>) },
          { key: 'since', header: h.columns.since, cell: (w) => <Age at={w.at_ms} now={at} /> },
        ]}
      />
    </section>
    <section aria-labelledby="health-actions">
      <h2 id="health-actions" className="caption">{h.actions}</h2>
      {view.actions.length === 0 ? <EmptyState text={h.noActions} /> : (
        <ul className="plain">
          {view.actions.map((a) => <li key={`${String(a.at_ms)}:${a.said}`}><span>{a.said}</span> <Age at={a.at_ms} now={at} /></li>)}
        </ul>
      )}
      {view.not_shown > 0 ? <p className="help">{h.older(view.not_shown)}</p> : null}
    </section>
    <section aria-labelledby="health-standby">
      <h2 id="health-standby" className="caption">{h.standby}</h2>
      <EmptyState text={h.noStandby} />
    </section>
  </>;
}
