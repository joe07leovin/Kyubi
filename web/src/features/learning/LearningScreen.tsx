// Learning (v27 learning.html): what Kyubi learns on this box at the left, with its state; the
// picked one at the right: what it learns from, what it found (ranges per state, the relation),
// its versions and the last training, and what it produces. Models are trained here and wait
// for approval in Decisions; ranges and curves learn as readings arrive.
import type { LearningPackView, LearningView } from '../../api/types';
import { isModel, packState, Said, useLearning, useLearningChange, type PackState } from '../../app/learning';
import { useEngine } from '../../app/engine';
import { Show } from '../../app/Polled';
import { useUrlState } from '../../app/url';
import { DetailList } from '../../components/DetailList';
import { EmptyState } from '../../components/EmptyState';
import { RelationChart } from '../../components/RelationChart';
import { ScreenHeader } from '../../components/ScreenHeader';
import { Table } from '../../components/Table';
import { TabPanel } from '../../components/TabPanel';
import type { Tab } from '../../components/ViewTabs';
import { en } from '../../strings/en';

const t = en.learning;
type Filter = 'all' | PackState;
const FILTERS: readonly Filter[] = ['all', 'use', 'waiting', 'learning'];
const marks = { use: 'ok', waiting: 'none', learning: 'none' } as const;

export function LearningScreen() {
  const [state] = useLearning();
  const [filter, setFilter] = useUrlState('filter', 'all');
  const [picked, setPicked] = useUrlState('pack');
  return <>
    <ScreenHeader title={t.title} />
    <Show state={state}>
      {(view) => {
        if (view.packs.length === 0) {
          return <div className="detail-head"><EmptyState text={t.none} /><a className="btn" data-primary href="#/learning/teach">{t.teach}</a></div>;
        }
        const count = (f: Filter) => view.packs.filter((p) => f === 'all' || packState(p) === f).length;
        const chosenFilter = FILTERS.find((f) => f === filter) ?? 'all';
        const shown = view.packs.filter((p) => chosenFilter === 'all' || packState(p) === chosenFilter);
        const chosen = shown.find((p) => p.id === picked) ?? shown[0] ?? null;
        const tabs: Tab<Filter>[] = [
          { id: 'all', label: t.all, count: count('all') },
          { id: 'use', label: t.inUse, count: count('use') },
          { id: 'learning', label: t.learningNow, count: count('learning') },
          { id: 'waiting', label: t.waiting, count: count('waiting') },
        ];
        return <>
          <TabPanel placement="page" label={t.filters} tabs={tabs.filter((x) => x.id === 'all' || (x.count ?? 0) > 0)} selected={chosenFilter} onSelect={setFilter}>
          <div className="rules-split">
            <ul className="plain rule-list learning-list" aria-label={t.list}>
              {shown.map((pack) => (
                <li key={pack.id}>
                  <button type="button" className="rule-row" aria-pressed={chosen?.id === pack.id} onClick={() => { setPicked(pack.id); }}>
                    <strong>{pack.label}</strong>
                    <StateWord state={packState(pack)} />
                    <span className="help">{t.rowLine(t.kinds[pack.kind], pack.inputs)}</span>
                  </button>
                </li>
              ))}
            </ul>
            {chosen === null ? null : <Pack key={chosen.id} view={view} pack={chosen} />}
          </div>
          </TabPanel>
        </>;
      }}
    </Show>
  </>;
}

function StateWord({ state }: { readonly state: PackState }) {
  return <span className="state"><span className={`mark mark-${marks[state]}`} aria-hidden="true" />{t.states[state]}</span>;
}

/** One learned item in full. */
function Pack({ view, pack }: { readonly view: LearningView; readonly pack: LearningPackView }) {
  const decide = useLearningChange();
  const model = isModel(pack);
  const [outside, setOutside] = useUrlState('outside');
  const evidence = pack.ranges.flatMap((range) => (range.display?.outside ?? []).map((sample) => ({ range, sample })))
    .sort((a, b) => b.sample.seq - a.sample.seq);
  return (
    <section className="rule-detail learning-detail" aria-label={pack.label}>
      <div className="detail-head">
        <div>
          <p className="caption">{t.head(t.kinds[pack.kind])}</p>
          <h2 className="detail-name">{pack.label}</h2>
        </div>
        <div className="acts"><a className="btn" data-primary href="#/learning/teach">{t.teach}</a>{model ? <button type="button" className="btn-2" disabled={decide.busy} onClick={() => { decide.run(view.view, 'pack', pack.id, { change: 'train' }); }}>{t.train}</button> : null}</div>
      </div>
      <Said decide={decide} done={t.trained} />
      <p className="help">{pack.description}</p>
      {outside === pack.id && evidence.length > 0 ? <section aria-label={t.outsideTitle}>
        <h3>{t.outsideTitle}</h3><p className="help">{t.outsideRecent(evidence.length, pack.outside)}</p>
        <ul className="plain facts-list">{evidence.map(({ range, sample }) => <li key={sample.seq} className="line">
          <time dateTime={new Date(sample.at_ms).toISOString()}>{new Date(sample.at_ms).toLocaleString()}</time>
          <span className="line">{en.list([range.input, range.display?.state_label ?? t.unlabelledState, range.display?.unit ? en.figure(sample.value) + ' ' + range.display.unit : t.noRangeUnit])}</span>
        </li>)}</ul>
      </section> : null}
      <div className="cols2">
        <section aria-label={t.learnsFrom}>
          <h3 className="caption">{t.learnsFrom}</h3>
          <DetailList rows={[
            { label: t.signals, value: pack.inputs.join(', ') },
            { label: t.target, value: pack.target },
            { label: t.state, value: pack.state },
            { label: t.readings, value: <span className="num">{t.readingsOf(pack.samples)}</span> },
          ]} />
          {pack.kind === 'normal-range' ? <>
            <h3 className="caption">{t.checked}</h3>
            <DetailList rows={[{ label: t.outside, value: evidence.length > 0 ? <button type="button" className="linkish" aria-expanded={outside === pack.id} onClick={() => { setOutside(outside === pack.id ? '' : pack.id); }}>{t.outsideOf(pack.outside)}</button> : <span className="num">{t.outsideOf(pack.outside)}</span> }]} />
          </> : null}
        </section>
        {/* The right column holds what this pack shows beside its inputs: model versions, the
            curve or the ranges (owner 2026-11-22: no empty column, nothing that isn't there). */}
        <section aria-label={model ? t.versions : pack.kind === 'relation-curve' ? t.curve : t.ranges}>
          {model ? <Versions pack={pack} /> : pack.kind === 'relation-curve' ? <Curve pack={pack} /> : pack.kind === 'normal-range' ? <Ranges pack={pack} /> : null}
        </section>
      </div>
    </section>
  );
}

function Ranges({ pack }: { readonly pack: LearningPackView }) {
  return <>
    <h3 className="caption">{t.ranges}</h3>
    {pack.ranges.length === 0 ? <EmptyState text={t.noRanges} /> : (
      <Table
        density="compact"
        caption={<span className="sr-only">{t.ranges}</span>}
        rows={pack.ranges}
        rowKey={(r) => `${r.input}:${String(r.state)}`}
        columns={[
          { key: 'input', header: t.rangeColumns.input, cell: (r) => r.input },
          { key: 'state', header: t.rangeColumns.state, cell: (r) => r.display?.state_label ?? t.unlabelledState },
          { key: 'mean', header: t.rangeColumns.mean, cell: (r) => r.display?.unit ? t.meanSpread(r.mean, r.spread) + ' ' + r.display.unit : t.noRangeUnit, align: 'end' },
          { key: 'band', header: t.observed, cell: (r) => r.display?.unit ? t.band(r.low, r.high) + ' ' + r.display.unit : t.noRangeUnit, align: 'end' },
          { key: 'n', header: t.rangeColumns.readings, cell: (r) => t.readingsOf(r.count), align: 'end' },
        ]}
      />
    )}
  </>;
}

function Curve({ pack }: { readonly pack: LearningPackView }) {
  const curve = pack.curve;
  const x = pack.inputs[0] ?? '';
  const y = pack.target ?? '';
  if (curve === null || curve.bins.length === 0) {
    return <><h3 className="caption">{t.curve}</h3><EmptyState text={t.noCurve} /></>;
  }
  return <>
    <h3 className="caption">{t.curve}</h3>
    <DetailList rows={[
      { label: t.fit, value: <span className="num">{t.fitLine(curve.a, curve.b, curve.c, x, y)}</span> },
      { label: t.explains, value: <span className="num">{t.explainsOf(curve.r2)}</span> },
    ]} />
    <RelationChart label={t.chart(x, y)} bins={curve.bins} at={(v) => curve.a + curve.b * v + curve.c * v * v} scale={(xl, xh, yl, yh) => t.scale(x, y, xl, xh, yl, yh)} />
  </>;
}

function Versions({ pack }: { readonly pack: LearningPackView }) {
  const { now } = useEngine();
  const run = pack.last_run;
  return <>
    <h3 className="caption">{t.versions}</h3>
    {pack.versions.length === 0 ? <EmptyState text={t.noVersions} /> : (
      <ul className="plain facts-list">
        {pack.versions.map((v) => (
          <li key={v.id} className="version-row">
            <span><strong>{t.versionWord(v.version)}</strong> {t.versionState(v.decision === null ? null : v.decision.approved)}</span>
            <span className="help">
              {v.decision === null
                ? <>{en.list([t.score(v.held_out_fit, v.held_out), ''])}<a className="more" href="#/decisions?filter=learning">{t.inDecisions}</a></>
                : t.decided(v.decision.approved, v.decision.by, en.at24(v.decision.at_ms, now()))}
            </span>
          </li>
        ))}
      </ul>
    )}
    {run === null ? null : <>
      <h3 className="caption">{t.lastRun}</h3>
      <DetailList rows={[
        { label: en.at24(run.finished_ms, now()), value: <span className="num">{t.ran(run.samples, run.epochs, run.finished_ms - run.started_ms)}</span> },
        { label: t.fit, value: <span className="num">{t.loss(run.first_loss, run.last_loss)}</span> },
      ]} />
    </>}
  </>;
}
