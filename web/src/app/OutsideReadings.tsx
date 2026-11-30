import type { LearningPackView } from '../api/types';
import { Said, useLearningChange } from './learning';
import { useUrlState } from './url';
import { useEngine } from './engine';
import { Table } from '../components/Table';
import { EmptyState } from '../components/EmptyState';
import { en } from '../strings/en';
import { useCatalogue } from '../visualisers/catalogue';
import { Slot } from '../visualisers/Slot';

const t = en.learning;
const HOUR_MS = 3_600_000;

export function OutsideReadings({ pack, digest }: { readonly pack: LearningPackView; readonly digest: string }) {
  const decide = useLearningChange();
  const [trend, setTrend] = useUrlState('trend');
  const now = useEngine().now();
  const chart = useCatalogue().find((v) => v.takes.includes('time_series'));
  const evidence = pack.ranges.flatMap((range) => (range.display?.outside ?? []).map((sample) => ({ range, sample })))
    .sort((a, b) => b.sample.seq - a.sample.seq);
  return <section aria-label={t.outsideTitle}>
    <div className="detail-head"><h3>{t.outsideTitle}</h3><span className="help">{t.outsideRecent(evidence.length, pack.outside)}</span></div>
    <Said decide={decide} done={t.answerSaved} />
    {evidence.length === 0 ? <EmptyState text={t.noOutside} /> : <Table density="compact" caption={t.outsideTitle} rows={evidence} rowKey={({ sample }) => String(sample.seq)}
      columns={[
        { key: 'when', header: t.readingColumns.when, cell: ({ sample }) => <time className="figure" title={en.when(sample.at_ms, now)} dateTime={new Date(sample.at_ms).toISOString()}>{en.shortWhen(sample.at_ms)}</time> },
        { key: 'machine', header: t.readingColumns.machine, cell: ({ sample }) => sample.machine },
        { key: 'state', header: t.rangeColumns.state, cell: ({ range }) => range.display?.state_label },
        { key: 'signal', header: t.rangeColumns.input, cell: ({ range }) => range.input },
        { key: 'read', header: t.readingColumns.reading, cell: ({ range, sample }) => range.display?.unit ? <span className="reading-unit"><span className="figure">{en.figure(sample.value)}</span> <small>{range.display.unit}</small></span> : t.noRangeUnit },
        { key: 'normal', header: t.previousRange, cell: ({ range, sample }) => range.display?.unit && sample.prior?.[0] !== undefined && sample.prior[1] !== undefined ? <span className="reading-unit"><span className="figure">{t.band(sample.prior[0], sample.prior[1])}</span> <small>{range.display.unit}</small></span> : null },
        { key: 'trend', header: t.trend, cell: ({ sample }) => sample.source && sample.address && chart ? <button type="button" className="linkish" aria-expanded={trend === String(sample.seq)} onClick={() => { setTrend(trend === String(sample.seq) ? '' : String(sample.seq)); }}>{t.trend}</button> : null },
        { key: 'answer', header: t.readingColumns.answer, cell: ({ sample }) => sample.fault == null ? <div className="acts answer-acts">{[true, false].map((fault) => <button key={String(fault)} type="button" className="btn-2" disabled={decide.busy} onClick={() => { decide.run(digest, 'pack', pack.id, { change: 'answer', seq: sample.seq, fault }); }}>{fault ? t.fault : t.noFault}</button>)}</div> : <span>{sample.fault ? t.fault : t.noFault}</span> },
      ]}
      details={({ range, sample }) => trend === String(sample.seq) && sample.source && sample.address && chart ? <Slot manifest={chart} label={t.trend} unavailable={en.source.trends.notStarted(chart.title)} view={{ signals: [{ source: sample.source, address: sample.address, label: range.input, unit: range.display?.unit ?? null }], from_ms: sample.at_ms - HOUR_MS, to_ms: sample.at_ms + HOUR_MS, points: 600 }} /> : null}
    />}
  </section>;
}
