// Kept: the trend of chosen signals and their latest values, each drawn by an installed
// visualiser in its own sandbox. The range and the signals are the person's, saved for them.
import { useMemo, useState } from 'react';
import { usePoll, useEngine, usePages } from '../../app/engine';
import { MAX_SIGNALS, useKeptView } from '../../app/views';
import type { ReadingView, SignalRef } from '../../api/types';
import { CursorControls } from '../../components/CursorControls';
import { Chip } from '../../components/Chip';
import { Select } from '../../components/Select';
import { Truncate } from '../../components/Truncate';
import { ViewTabs } from '../../components/ViewTabs';
import { en } from '../../strings/en';
import type { SignalLabel } from '../../visualisers/contract';
import { useCatalogue } from '../../visualisers/catalogue';
import { Slot, type View } from '../../visualisers/Slot';

const t = en.source.trends;
const HOUR = 3_600_000;
const EIGHT_HOURS = 28_800_000;
const DAY = 86_400_000;
const WEEK = 604_800_000;
const MONTH = 2_592_000_000;
/** The ranges offered, longest within the read side's coarsest ring. */
const RANGES = [HOUR, EIGHT_HOURS, DAY, WEEK, MONTH] as const;
/** About this many points per signal: one per two pixels of a wide chart. */
const POINTS = 600;
const MINUTE = 60_000;

const key = (s: SignalRef) => `${s.source}\u0000${s.address}`;
const refOf = (r: ReadingView): SignalRef | null => r.source === null || r.address === null ? null : { source: r.source, address: r.address };

export function Trends() {
  const engine = useEngine();
  const installed = useCatalogue();
  const [saved, change] = useKeptView({ signals: [], range_ms: EIGHT_HOURS });
  const pages = usePages('trend-signals');
  const [remembered, remember] = useState<ReadonlyMap<string, SignalLabel>>(() => new Map());
  const [readings] = usePoll((client, signal) => client.readings({ after: pages.after, limit: engine.settings.page_items }, signal),
    JSON.stringify(['kept-readings', pages.after]));
  const known = useMemo(() => readings.kind === 'ready' ? readings.data.page.items : [], [readings]);
  const labels: SignalLabel[] = useMemo(() => saved.signals.map((s) => {
    const reading = known.find((r) => r.source === s.source && r.address === s.address);
    if (reading === undefined) { return remembered.get(key(s)) ?? { ...s, label: `${s.source} ${s.address}`, unit: null }; }
    return { ...s, label: reading.meaning ?? reading.point, unit: reading.unit };
  }), [saved.signals, known, remembered]);
  // The range ends at the next whole minute, so a view stays the same between refreshes.
  const to = Math.ceil(engine.now() / MINUTE) * MINUTE;
  const view: View = useMemo(() => ({ signals: labels, from_ms: to - saved.range_ms, to_ms: to, points: POINTS }), [labels, to, saved.range_ms]);
  const choosable = known.map(refOf).filter((r): r is SignalRef => r !== null && !saved.signals.some((s) => key(s) === key(r)));
  const hasSignals = saved.signals.length > 0;
  const main = installed.filter((m) => m.takes.includes('time_series'));
  const side = installed.filter((m) => !m.takes.includes('time_series'));
  return (
    <section className="trends" aria-label={t.title}>
      <div className="trend-tools">
        {hasSignals ? <ViewTabs label={t.range} selected={String(saved.range_ms)} onSelect={(id) => { change((old) => ({ ...old, range_ms: Number(id) })); }} tabs={RANGES.map((r) => ({ id: String(r), label: t.ranges(r) }))} /> : null}
        <ul className="trend-signals" aria-label={t.signals}>
          {labels.map((s) => (
            <li key={key(s)}>
              <Chip><span className="chip-text"><Truncate text={s.label} /></span>{s.unit === null ? null : <span className="unit">{s.unit}</span>}
                <button type="button" className="chip-remove" aria-label={t.remove(s.label)} onClick={() => { change((old) => ({ ...old, signals: old.signals.filter((o) => key(o) !== key(s)) })); }}>{t.removeMark}</button>
              </Chip>
            </li>
          ))}
        </ul>
        {saved.signals.length < MAX_SIGNALS && choosable.length > 0 ? (
          <label className="trend-add">
            <span className="caption">{t.add}</span>
            <Select value="" onChange={(event) => {
              const picked = choosable.find((r) => key(r) === event.target.value);
              if (picked !== undefined) {
                const reading = known.find((item) => item.source === picked.source && item.address === picked.address);
                remember((old) => {
                  const next = new Map([...old].filter(([id]) => saved.signals.some((item) => key(item) === id)));
                  next.set(key(picked), { ...picked, label: reading?.meaning ?? reading?.point ?? `${picked.source} ${picked.address}`, unit: reading?.unit ?? null });
                  return next;
                });
                change((old) => ({ ...old, signals: [...old.signals, picked].slice(0, MAX_SIGNALS) }));
              }
            }}>
              <option value="">{t.choose}</option>
              {choosable.map((r) => {
                const reading = known.find((k) => k.source === r.source && k.address === r.address);
                return <option key={key(r)} value={key(r)}>{reading?.meaning ?? reading?.point ?? `${r.source} ${r.address}`}</option>;
              })}
            </Select>
          </label>
        ) : null}
        <CursorControls label={en.catalogue.trendPages}
          previous={pages.index === 0 ? null : pages.previous}
          next={readings.kind !== 'ready' || readings.data.page.next === null ? null : () => {
            if (readings.data.page.next !== null) { pages.next(readings.data.page.next); }
          }} />
        {hasSignals ? <span className="caption trend-saved">{t.saved}</span> : null}
      </div>
      {!hasSignals ? <p className="help">{t.empty}</p> : installed.length === 0 ? <p className="caption">{t.none}</p> : (
        <div className="trend-slots">
          <div className="trend-main">{main.map((m) => <Slot key={m.id} manifest={m} view={view} label={m.title} unavailable={t.notStarted(m.title)} />)}</div>
          {side.length === 0 ? null : <div className="trend-side">{side.map((m) => <Slot key={m.id} manifest={m} view={view} label={m.title} unavailable={t.notStarted(m.title)} />)}</div>}
        </div>
      )}
      {hasSignals && installed.length > 0 ? <p className="caption trend-note">{t.packages}</p> : null}
    </section>
  );
}
