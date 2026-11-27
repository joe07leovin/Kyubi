import type { LearningPackView } from '../api/types';
import { Said, useLearningChange } from './learning';
import { useUrlState } from './url';
import { EmptyState } from '../components/EmptyState';
import { en } from '../strings/en';
import { useCatalogue } from '../visualisers/catalogue';
import { Slot } from '../visualisers/Slot';

const t = en.learning;
const HOUR_MS = 3_600_000;

export function OutsideReadings({ pack, digest }: { readonly pack: LearningPackView; readonly digest: string }) {
  const decide = useLearningChange();
  const [trend, setTrend] = useUrlState('trend');
  const chart = useCatalogue().find((v) => v.takes.includes('time_series'));
  const evidence = pack.ranges.flatMap((range) => (range.display?.outside ?? []).map((sample) => ({ range, sample })))
    .sort((a, b) => b.sample.seq - a.sample.seq);
  return <section aria-label={t.outsideTitle}>
    <div className="detail-head"><h3>{t.outsideTitle}</h3><span className="help">{t.outsideRecent(evidence.length, pack.outside)}</span></div>
    <Said decide={decide} done={t.answerSaved} />
    {evidence.length === 0 ? <EmptyState text={t.noOutside} /> : <ul className="plain facts-list">
      {evidence.map(({ range, sample }) => {
        const unit = range.display?.unit;
        const reading = unit ? en.figure(sample.value) + ' ' + unit : t.noRangeUnit;
        return <li key={sample.seq} className="learning-reading">
          <div><time dateTime={new Date(sample.at_ms).toISOString()}>{new Date(sample.at_ms).toLocaleString()}</time>
            <span>{[sample.machine, range.display?.state_label, range.input].filter(Boolean).join(' · ')}</span>
          </div>
          <div><strong className="num">{reading}</strong>
            {unit && sample.prior?.[0] !== undefined && sample.prior[1] !== undefined ? <span>{t.previousRange} {t.band(sample.prior[0], sample.prior[1])} {unit}</span> : null}
            {sample.source && sample.address && chart ? <button type="button" className="linkish" aria-expanded={trend === String(sample.seq)} onClick={() => { setTrend(trend === String(sample.seq) ? '' : String(sample.seq)); }}>{t.trend}</button> : null}
          </div>
          <div className="acts">{sample.fault == null ? [true, false].map((fault) => <button key={String(fault)} type="button" className="btn-2" disabled={decide.busy} onClick={() => { decide.run(digest, 'pack', pack.id, { change: 'answer', seq: sample.seq, fault }); }}>{fault ? t.fault : t.noFault}</button>) : <span>{sample.fault ? t.fault : t.noFault}</span>}</div>
          {trend === String(sample.seq) && sample.source && sample.address && chart ? <div className="reading-trend"><Slot manifest={chart} label={t.trend} unavailable={en.source.trends.notStarted(chart.title)} view={{ signals: [{ source: sample.source, address: sample.address, label: range.input, unit: unit ?? null }], from_ms: sample.at_ms - HOUR_MS, to_ms: sample.at_ms + HOUR_MS, points: 600 }} /></div> : null}
        </li>;
      })}
    </ul>}
  </section>;
}
