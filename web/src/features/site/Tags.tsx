// Site › Tags (owner-approved docs/designs/site-tags.html): the naming pattern Kyubi read from the
// tag names, one card per position (what it is, each value with its meaning, count or unit,
// editable), how many waiting tags fit it ("Place all N") and how many need a look ("Review"),
// and the tags with where each goes. Placing is one mapping change, reviewed and applied by the
// engine, undone as a group. Set-up step 4 opens this page with its step band.
import { MappingRefusal } from '../../app/ConfirmationEvidence';
import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useState } from 'react';
import type { NamePattern, PatternColumn, PatternRow, TagPatternView, TagRef, TagShow } from '../../api/types';
import { queryKeys } from '../../api/queryKeys';
import { operation, useEngineChange, type Outcome } from '../../app/change';
import { useEngine, usePages, usePoll, type Pages } from '../../app/engine';
import { Show } from '../../app/Polled';
import { useUrlState } from '../../app/url';
import { Chip } from '../../components/Chip';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { EmptyState } from '../../components/EmptyState';
import { tone } from '../../components/State';
import { CursorControls } from '../../components/CursorControls';
import { Truncate } from '../../components/Truncate';
import { Select } from '../../components/Select';
import { Table } from '../../components/Table';
import { TextField } from '../../components/TextField';
import { ViewTabs } from '../../components/ViewTabs';
import { after, within } from '../../lib/timers';
import { tagDigest } from '../../lib/tagDigest';
import { en } from '../../strings/en';

const t = en.tags;
/** Typing a meaning settles this long before the engine reads the pattern again. */
const SETTLE_MS = 300;
const SHOWS: readonly TagShow[] = ['all', 'placed', 'waiting', 'fit', 'misfit'];
const SETUP_STEP = 4;
const SETUP_STEPS = 6;
const key = (tag: TagRef) => `${tag.device}\t${tag.address}`;
const isShow = (value: string): value is TagShow => SHOWS.some((s) => s === value);

function useSettled<T>(value: T): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => after(SETTLE_MS, () => { setSettled(value); }), [value]);
  return settled;
}

export function Tags() {
  const { settings } = useEngine();
  const [asked, setShow] = useUrlState('show', 'waiting');
  const [search, setSearch] = useUrlState('q');
  const [from] = useUrlState('from');
  const show: TagShow = isShow(asked) ? asked : 'waiting';
  const [pattern, setPattern] = useState<NamePattern | null>(null);
  const [selectedRows, setSelectedRows] = useState<ReadonlyMap<string, PatternRow>>(() => new Map());
  const [skipped, setSkipped] = useState<ReadonlySet<string>>(() => new Set());
  const pages = usePages('tag-rows');
  const settled = useSettled(pattern);
  const settledSearch = useSettled(search);
  const [state] = usePoll(
    (client, signal) => client.tagPattern({ pattern: settled, show, search: settledSearch === '' ? null : settledSearch, after: pages.after, limit: settings.page_items }, signal),
    `tag-pattern:${JSON.stringify(settled)}:${show}:${settledSearch}:${pages.after ?? ''}`,
  );
  const setup = from === 'setup';
  return <>
    {setup ? (
      <div className="step-band" {...tone('selected')}>
        <span>{t.band(SETUP_STEP, SETUP_STEPS, en.setup.step.tags)}</span>
        <a href="#/setup?step=outputs">{t.footNext}</a>
      </div>
    ) : null}
    {state.kind === 'refused' && state.code === 'not_found' ? <EmptyState text={t.noneYet} /> : (
      <Show state={state}>
        {(view) => view.total === 0 && search === '' && selectedRows.size === 0 ? <EmptyState text={t.none} /> : (
          <TagsBody view={view} pattern={pattern ?? view.pattern} pages={pages}
            onPattern={(value) => { pages.first(); setPattern(value); }} show={show}
            onShow={(value) => { pages.first(); setShow(value); }} search={search}
            onSearch={(value) => { pages.first(); setSearch(value); }}
            selectedRows={selectedRows} setSelectedRows={setSelectedRows} skipped={skipped} setSkipped={setSkipped} />
        )}
      </Show>
    )}
    {setup ? (
      <div className="step-foot">
        <a className="btn-2" href="#/setup?step=sources">{t.footBack}</a>
        <a className="btn-2" href="#/setup?step=outputs">{t.footNext}</a>
      </div>
    ) : null}
  </>;
}

interface Placing {
  readonly busy: boolean;
  readonly said: Outcome | null;
  /** The tags of the last placing, for Undo. */
  readonly last: readonly TagRef[];
  readonly undone: number;
  readonly place: (view: TagPatternView, pattern: NamePattern, tags: readonly TagRef[] | null, cells: Readonly<Record<string, string>>, done?: () => void) => void;
  readonly undo: (view: TagPatternView) => void;
}

/** One placing at a time: reviewed on the view it was made on, applied, then every view reloads. */
function usePlacing(): Placing {
  const { client, settings } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Outcome | null>(null);
  const [last, setLast] = useState<readonly TagRef[]>([]);
  const [undone, setUndone] = useState(0);
  const finish = async (outcome: Outcome, placed: readonly TagRef[]) => {
    // The outcome and what it placed together, before the list is read again: the line says
    // how many from the first moment (it used to say "0 tags placed" until the refresh ended).
    setBusy(false);
    setSaid(outcome);
    setLast(outcome.kind === 'done' ? placed : []);
    await cache.invalidateQueries({ queryKey: queryKeys.engine });
  };
  /** Every waiting tag that fits, page by page, so a placing of all of them can be undone. */
  const fitting = async (pattern: NamePattern): Promise<TagRef[]> => {
    const out: TagRef[] = [];
    let after: string | null = null;
    do {
      const page: TagPatternView = await within(settings.change_wait_ms, (signal) => client.tagPattern({ pattern, show: 'fit', search: null, after, limit: settings.page_items }, signal));
      out.push(...page.rows.items.map((r) => r.tag));
      after = page.rows.next;
    } while (after !== null);
    return out;
  };
  return {
    busy, said, last, undone,
    place: (view, pattern, tags, cells, done) => {
      setBusy(true);
      setSaid(null);
      setUndone(0);
      let chosen: readonly TagRef[] = [];
      void operation(async () => {
        chosen = tags ?? await fitting(pattern);
        const digest = tags === null ? view.fit_digest : await tagDigest(chosen);
        const evidence = view.evidence.find((e) => !e.needs_shift)?.id;
        return engineChange(() => client.review(view.view, {
          edit: 'place', pattern, tags: tags ?? [], count: tags === null ? view.fit : chosen.length, digest, cells,
          ...(evidence === undefined ? {} : { evidence }),
        }).then((review) => client.apply(review)));
      }).then(async (outcome) => {
        await finish(outcome, chosen);
        if (outcome.kind === 'done') { done?.(); }
      });
    },
    undo: (view) => {
      const tags = last;
      setBusy(true);
      void engineChange(() => client.review(view.view, { edit: 'unplace', tags }).then((review) => client.apply(review))).then(async (outcome) => {
        await finish(outcome, []);
        if (outcome.kind === 'done') { setUndone(tags.length); setSaid(null); }
      });
    },
  };
}

function TagsBody({ view, pattern, onPattern, show, onShow, search, onSearch, pages, selectedRows, setSelectedRows, skipped, setSkipped }: {
  readonly view: TagPatternView;
  readonly pattern: NamePattern;
  readonly onPattern: (pattern: NamePattern) => void;
  readonly show: TagShow;
  readonly onShow: (show: TagShow) => void;
  readonly search: string;
  readonly onSearch: (search: string) => void;
  readonly pages: Pages;
  readonly selectedRows: ReadonlyMap<string, PatternRow>;
  readonly setSelectedRows: (rows: ReadonlyMap<string, PatternRow>) => void;
  readonly skipped: ReadonlySet<string>;
  readonly setSkipped: (keys: ReadonlySet<string>) => void;
}) {
  const placing = usePlacing();
  const [changing, setChanging] = useState(false);
  const [cells, setCells] = useState<Readonly<Record<string, string>>>({});
  const rows = view.rows.items.filter((r) => !skipped.has(key(r.tag)));
  const selected = new Set(selectedRows.keys());
  const chosen = [...selectedRows.values()].map((row) => row.tag);
  const visibleCount = rows.filter((row) => selected.has(key(row.tag))).length;
  const clear = () => { setSelectedRows(new Map()); };
  const setSelected = (keys: ReadonlySet<string>) => {
    const next = new Map([...selectedRows].filter(([id]) => keys.has(id)));
    for (const row of rows) {
      const id = key(row.tag);
      if (!row.placed && keys.has(id)) { next.set(id, row); }
    }
    setSelectedRows(next);
  };
  const named = pattern.positions.some((p) => p.role !== '');
  const sources = view.sources.join(', ');
  const setPosition = (at: number, change: Partial<NamePattern['positions'][number]>) => {
    onPattern({ ...pattern, positions: pattern.positions.map((p, i) => (i === at ? { ...p, ...change } : p)) });
  };
  return <>
    <div className="tags-filters">
      <label htmlFor="tags-search" className="sr-only">{t.search}</label>
      <input id="tags-search" className="input" type="search" placeholder={t.search} value={search} onChange={(e) => { onSearch(e.target.value); }} />
      <ViewTabs
        label={t.show}
        selected={show === 'fit' || show === 'misfit' ? 'waiting' : show}
        onSelect={onShow}
        tabs={[
          { id: 'all', label: t.shows.all(view.total) },
          { id: 'placed', label: t.shows.placed(view.placed) },
          { id: 'waiting', label: t.shows.waiting(view.waiting) },
        ]}
      />
    </div>
    <section className="tags-panel" aria-labelledby="tags-pattern">
      <h2 id="tags-pattern">{t.pattern}</h2>
      {/* The machine kinds found in the names (the typed position's values), once a source is
          connected; the schema's dictionary only gives each its meaning. */}
      {view.sources.length === 0 ? null : <KindsFound column={view.positions.find((c) => c.typed) ?? null} />}
      <p className="lead">{t.readFrom(sources)}<span className="mono">{view.example}</span>{t.positionsOf(view.positions.length, view.patterned, view.total)}</p>
      <div className="positions">
        {view.positions.map((column, at) => (
          <PositionCard key={column.values.map((v) => v.value).join(' ')} at={at} column={column} view={view} role={pattern.positions[at]?.role ?? ''} meanings={pattern.positions[at]?.meanings ?? {}}
            onRole={(role) => { setPosition(at, { role }); }}
            onMeaning={(value, meaning) => { setPosition(at, { meanings: { ...pattern.positions[at]?.meanings, [value]: meaning } }); }} />
        ))}
      </div>
    </section>
    <section className="tags-panel" aria-labelledby="tags-waiting">
      <h2 id="tags-waiting">{t.waiting(view.waiting)}</h2>
      <div className="fit-split">
        <div className="fit-half" {...tone(view.fit > 0 ? 'ok' : null)}>
          <p className="fit-line"><span><strong className="figure">{t.fit(view.fit)}</strong></span><Chip>{t.ready}</Chip></p>
          <p className="help">{named ? t.fitLead : t.noLevel}</p>
          {/* The levels a tag cannot be placed without that nothing fills yet: said before placing. */}
          {view.missing.length === 0 ? null : <p className="help" role="note">{t.missingLevels(view.missing.map((l) => l.header))}</p>}
          <button type="button" className="btn" disabled={placing.busy || view.fit === 0 || !named || view.missing.length > 0} onClick={() => { placing.place(view, pattern, null, {}); }}>{t.placeAll(view.fit)}</button>
        </div>
        <div className="fit-half" {...tone(view.misfit > 0 ? 'warn' : null)}>
          <p className="fit-line"><span><strong className="figure">{t.misfit(view.misfit)}</strong></span><Chip>{t.needLook}</Chip></p>
          <p className="help">{t.misfitLead}</p>
          <button type="button" className="btn-2" disabled={view.misfit === 0} onClick={() => { onShow('misfit'); }}>{t.review(view.misfit)}</button>
        </div>
      </div>
      <div className="said" role="status">
        {placing.said === null ? null : placing.said.kind === 'done' ? (
          <p className="undo-line">{t.placed(placing.last.length)}{' '}<button type="button" className="linkish" disabled={placing.busy || placing.last.length === 0} onClick={() => { placing.undo(view); }}>{t.undo}</button></p>
        ) : <p role="alert">{placing.said.kind === 'refused' ? <MappingRefusal outcome={placing.said} /> : en.unreachable.title}</p>}
        {placing.undone > 0 ? <p className="undo-line">{t.undone(placing.undone)}</p> : null}
      </div>
      {rows.length === 0 ? <EmptyState text={t.noRows} /> : (
        <Table<PatternRow>
          density="compact"
          caption={t.waiting(view.waiting)}
          rows={rows}
          rowKey={(r) => key(r.tag)}
          select={{ selected, onChange: setSelected, label: (r) => t.select(r.name), allowed: (r) => !r.placed, allLabel: t.selectAll }}
          columns={[
            { key: 'name', header: t.columns.name, cell: (r) => <Truncate text={r.name} mono /> },
            { key: 'place', header: show === 'placed' ? t.columns.placed : t.columns.place, cell: (r) => (r.place.length === 0 ? <span className="help">{t.nowhere}</span> : <Truncate text={r.place.join(' › ')} />) },
            { key: 'why', header: t.columns.why, cell: (r) => <span {...tone(!r.placed && !r.fits ? 'warn' : null)} className="chip"><Truncate text={r.why} /></span> },
            { key: 'last', header: t.columns.last, align: 'end', cell: (r) => (r.last === null ? null : <span className="figure">{r.last}</span>) },
          ]}
        />
      )}
      <CursorControls label={t.waiting(view.waiting)}
        previous={pages.index === 0 ? null : pages.previous}
        next={view.rows.next === null ? null : () => { if (view.rows.next !== null) { pages.next(view.rows.next); } }} />
      {selected.size === 0 ? null : (
        <div className="bulk-bar" {...tone('selected')}>
          <span><strong className="figure">{t.selectionScope(visibleCount, selected.size - visibleCount)}</strong></span>
          <button type="button" className="btn-2 btn-blued" disabled={placing.busy || chosen.length === 0 || (!named && [...selectedRows.values()].every((row) => row.place.length === 0))} onClick={() => { placing.place(view, pattern, chosen, {}, () => { clear(); }); }}>{t.accept}</button>
          <button type="button" className="btn-2" disabled={placing.busy || chosen.length === 0} onClick={() => { setCells({}); setChanging(true); }}>{t.changePlace}</button>
          <button type="button" className="linkish" onClick={() => { setSkipped(new Set([...skipped, ...selected])); clear(); }}>{t.skip}</button>
        </div>
      )}
    </section>
    {changing ? (
      <ConfirmDialog
        title={t.changeTitle}
        body={t.changeBody(chosen.length)}
        confirmLabel={t.changeApply}
        cancelLabel={t.cancel}
        busy={placing.busy}
        onCancel={() => { setChanging(false); }}
        onConfirm={() => {
          const filled: Record<string, string> = {};
          for (const [level, value] of Object.entries(cells)) { if (value.trim() !== '') { filled[level] = value.trim(); } }
          placing.place(view, pattern, chosen, filled, () => { setChanging(false); clear(); });
        }}
      >
        {view.levels.map((level) => (
          <TextField key={level.column} id={`place-${level.column}`} label={level.header} value={cells[level.column] ?? ''} onChange={(v) => { setCells({ ...cells, [level.column]: v }); }} />
        ))}
      </ConfirmDialog>
    ) : null}
  </>;
}

/** The kinds of machine the names hold: each typed value's meaning and how many tags carry it. */
function KindsFound({ column }: { readonly column: PatternColumn | null }) {
  if (column === null || column.values.length === 0) {
    return null;
  }
  return (
    <div className="kinds-found">
      <h3 className="caption">{t.kindsFound}</h3>
      <ul className="plain chip-row">{column.values.map((v) => <li key={v.value} className="chip"><Truncate text={t.kindFound(v.meaning === '' ? v.value : v.meaning, v.count)} /></li>)}</ul>
    </div>
  );
}

/** One position of the names: what it is (a level or ignored), each value with its meaning. */
function PositionCard({ at, column, view, role, meanings, onRole, onMeaning }: {
  readonly at: number;
  readonly column: PatternColumn;
  readonly view: TagPatternView;
  readonly role: string;
  readonly meanings: Readonly<Record<string, string>>;
  readonly onRole: (role: string) => void;
  readonly onMeaning: (value: string, meaning: string) => void;
}) {
  const { settings } = useEngine();
  const [all, setAll] = useState(false);
  const [find, setFind] = useState('');
  const n = at + 1;
  const units = column.values.some((v) => v.unit !== null);
  const long = column.values.length > settings.card_values;
  const wanted = find.trim().toLowerCase();
  const matching = wanted === ''
    ? column.values
    : column.values.filter((v) => v.value.toLowerCase().includes(wanted) || (meanings[v.value] ?? v.meaning).toLowerCase().includes(wanted));
  const shown = all ? matching : matching.slice(0, settings.card_values);
  return (
    <div className="position-card" {...tone(role === '' ? null : 'selected')}>
      <label className="sr-only" htmlFor={`position-${String(n)}`}>{t.positionIs(n)}</label>
      <Select id={`position-${String(n)}`} className="position-role" value={role} onChange={(e) => { onRole(e.target.value); }}>
        {view.levels.map((l) => <option key={l.column} value={l.column}>{l.header}</option>)}
        <option value="">{t.ignore}</option>
      </Select>
      {column.proposal !== null && column.proposal.role !== '' && role === column.proposal.role ? <p className="help">{t.proposed(column.proposal.reason, column.proposal.confidence)}</p> : null}
      <p className="help">{column.typed ? t.typed(n, column.distinct) : t.position(n, column.distinct)}</p>
      {long && all ? <TextField id={`position-find-${String(n)}`} label={t.findValue(n)} value={find} onChange={setFind} /> : null}
      <div className="position-values" role="group" aria-label={t.valuesOf(n)}>
        {shown.map((v) => (
          <div key={v.value} className="position-value">
            <Truncate text={v.value} mono />
            <input className="input" aria-label={t.meaningOf(v.value)} value={meanings[v.value] ?? v.meaning} onChange={(e) => { onMeaning(v.value, e.target.value); }} />
            <span className="figure">{units ? (v.unit ?? '') : en.count(v.count)}</span>
            {v.measure === null ? null : <span className="position-measure" title={v.measure.reason}><Truncate text={t.measureOf(v.measure.measure, v.measure.unit)} /></span>}
          </div>
        ))}
      </div>
      {long ? <button type="button" className="linkish" aria-expanded={all} onClick={() => { setAll(!all); setFind(''); }}>{all ? t.showFewer(settings.card_values) : t.showAll(column.values.length)}</button> : null}
      {column.not_shown > 0 ? <p className="help">{t.more(column.not_shown)}</p> : null}
    </div>
  );
}
