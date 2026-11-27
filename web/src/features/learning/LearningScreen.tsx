import { OutsideReadings } from '../../app/OutsideReadings';
// Learning (v27 learning.html): what Kyubi learns on this box at the left, with its state; the
// picked one at the right: what it learns from, what it found (ranges per state, the relation),
// its versions and the last training, and what it produces. Models are trained here and wait
// for approval in Decisions; ranges and curves learn as readings arrive.
import type { LearningPackView, LearningView } from '../../api/types';
import { learningKindLabel, isModel, packState, Said, useLearning, useLearningChange, type PackState } from '../../app/learning';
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
          <div className="rules-split learning-split">
            <div className="learning-index">
              <div className="detail-head">
                <h2 className="caption">{t.learned}</h2>
                <a className="btn-2" href="#/learning/teach">{t.teach}</a>
              </div>
              <ul className="plain rule-list learning-list" aria-label={t.list}>
                {shown.map((pack) => (
                  <li key={pack.id}>
                    <button type="button" className="rule-row" aria-pressed={chosen?.id === pack.id} onClick={() => { setPicked(pack.id); }}>
                      <strong>{pack.label}</strong>
                      <span>{pack.description}</span>
                      <span className="help"><StateWord state={packState(pack)} />{pack.outside > 0 ? ' · ' + t.outsideCount(pack.outside) : null}</span>
                    </button>
                  </li>
                ))}
              </ul>
            </div>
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
  const scores = pack.ranges.flatMap((r) => r.display?.outside.flatMap((s) => typeof s.agrees === 'boolean' ? [s.agrees] : []) ?? []);
  return (
    <section className="rule-detail learning-detail" aria-label={pack.label}>
      <div className="detail-head">
        <div>
          <p className="caption">{t.head(learningKindLabel(pack))}</p>
          <h2 className="detail-name">{pack.label}</h2>
        </div>
        <div className="acts">{model ? <button type="button" className="btn-2" disabled={decide.busy} onClick={() => { decide.run(view.view, 'pack', pack.id, { change: 'train' }); }}>{t.train}</button> : null}</div>
      </div>
      <Said decide={decide} done={t.trained} />
      <p className="help">{pack.description}</p>
      {pack.kind === 'normal-range' ? <OutsideReadings pack={pack} digest={view.view} /> : null}
      {pack.kind === 'normal-range' ? <Ranges pack={pack} /> : null}
      <div className="cols2">
        <section aria-label={t.learnsFrom}>
          <h3 className="caption">{t.learnsFrom}</h3>
          <DetailList rows={[
            { label: t.signals, value: pack.inputs.join(', ') },
            { label: t.target, value: pack.target },
            { label: t.state, value: pack.state },
            { label: t.readings, value: <span className="num">{t.readingsOf(pack.samples)}</span> },
          ]} />
        </section>
        <section aria-label={t.versionUse}>
          <h3 className="caption">{t.versionUse}</h3>
          <DetailList rows={[
            { label: t.produces, value: pack.target ?? learningKindLabel(pack) },
            ...(pack.kind === 'normal-range' ? [{ label: t.checkedAgainst, value: t.answersScore(scores.filter(Boolean).length, scores.length) }] : []),
          ]} />
          {model ? <Versions pack={pack} /> : pack.kind === 'relation-curve' ? <Curve pack={pack} /> : null}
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
  const xUnit = curve.units?.[0];
  const yUnit = curve.units?.[1];
  if (!xUnit || !yUnit) {
    return <><h3 className="caption">{t.curve}</h3><EmptyState text={t.noRangeUnit} /></>;
  }
  return <>
    <h3 className="caption">{t.curve}</h3>
    <DetailList rows={[
      { label: t.fit, value: <span className="num">{t.fitLine(curve.a, curve.b, curve.c, x, y)}</span> },
      { label: t.explains, value: <span className="num">{t.explainsOf(curve.r2)}</span> },
    ]} />
    <RelationChart label={t.chart(x, y)} bins={curve.bins} at={(v) => curve.a + curve.b * v + curve.c * v * v} scale={(xl, xh, yl, yh) => t.scale(xUnit, yUnit, xl, xh, yl, yh)} />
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
