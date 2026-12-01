// Site Tags places a reviewed selection in one mapping change and keeps the batch for undo.
import { MappingRefusal } from '../../app/ConfirmationEvidence';
import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useState } from 'react';
import type { NamePattern, PatternColumn, PatternRow, TagPatternView, TagRef, TagShow } from '../../api/types';
import { queryKeys } from '../../api/queryKeys';
import { operation, useEngineChange, type Outcome } from '../../app/change';
import { useEngine, usePages, usePoll, type Pages } from '../../app/engine';
import { Show } from '../../app/Polled';
import { useUrlState } from '../../app/url';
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
import { useConceptLabels } from '../../app/Concept';

const t = en.tags;
/** Typing a meaning settles this long before the engine reads the pattern again. */
const SETTLE_MS = 300;
const PREVIEW_ROWS = 3;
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

/** `bannered`: a fault banner shows above, and its action is the page's one primary. */
export function Tags({ bannered = false }: { readonly bannered?: boolean }) {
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
          <TagsBody view={view} pattern={pattern ?? view.pattern} pages={pages} bannered={bannered}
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
  readonly place: (view: TagPatternView, pattern: NamePattern, tags: readonly TagRef[] | null, cells: Readonly<Record<string, string>>, evidence: string, fixPastFrom: number | undefined, except: ReadonlySet<string>, includeFits: boolean, done?: () => void) => void;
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
    if (outcome.kind === 'done') { setLast(placed); }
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
    place: (view, pattern, tags, cells, evidence, fixPastFrom, except, includeFits, done) => {
      setBusy(true);
      setSaid(null);
      setUndone(0);
      let chosen: readonly TagRef[] = [];
      void operation(async () => {
        const allFits = includeFits;
        const fits = allFits ? await fitting(pattern) : [];
        const members = new Map(fits.filter((tag) => !except.has(key(tag))).map((tag) => [key(tag), tag]));
        for (const tag of tags ?? []) { members.set(key(tag), tag); }
        chosen = [...members.values()];
        const digest = tags === null && !except.size ? view.fit_digest : await tagDigest(chosen);
        return engineChange(() => client.review(view.view, {
          edit: 'place', pattern, tags: tags === null && !except.size ? [] : chosen, count: tags === null && !except.size ? view.fit : chosen.length, digest, cells,
          ...(evidence ? { evidence } : {}), ...(fixPastFrom === undefined ? {} : { fix_past_from: fixPastFrom }),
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

function TagsBody({ view, pattern, onPattern, show, onShow, search, onSearch, pages, selectedRows, setSelectedRows, skipped, setSkipped, bannered }: {
  readonly bannered: boolean;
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
  const groupOf = (row: PatternRow) => row.placed ? t.placedGroup : row.fits && row.place.length > 0 && view.missing.length === 0 ? t.fitsGroup : row.place.length && !view.missing.length ? t.suggestsGroup : t.needsGroup;
  const order = [t.fitsGroup, t.suggestsGroup, t.needsGroup, t.placedGroup];
  const rows = [...view.rows.items].sort((a, b) => order.indexOf(groupOf(a)) - order.indexOf(groupOf(b)));
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set());
  const groupKey: Readonly<Record<string, string>> = { [t.fitsGroup]: 'fit', [t.suggestsGroup]: 'suggested', [t.needsGroup]: 'needs', [t.placedGroup]: 'placed' };
  const groupSize = (label: string) => view.group_counts?.[groupKey[label] ?? ''] ?? rows.filter((row) => groupOf(row) === label).length;
  const displayed = order.flatMap((label) => {
    const items = rows.filter((row) => groupOf(row) === label);
    return expanded.has(label) ? items : items.slice(0, PREVIEW_ROWS);
  });
  const picked = new Map(selectedRows);
  for (const row of rows) {
    if (groupOf(row) === t.fitsGroup && !skipped.has(key(row.tag))) { picked.set(key(row.tag), row); }
  }
  const selected = new Set(picked.keys());
  const chosen = [...picked.values()].map((row) => row.tag);
  const allFits = show === 'waiting' && search === '' && view.missing.length === 0 && pattern.positions.some((position) => position.role !== '') && (view.group_counts?.fit ?? view.fit) === view.fit;
  const extras = [...picked.values()].filter((row) => !row.fits).map((row) => row.tag);
  const totalPicked = allFits ? Math.max(0, view.fit - skipped.size) + extras.length : chosen.length;
  const clear = () => { setSelectedRows(new Map()); setSkipped(new Set()); };
  const setSelected = (keys: ReadonlySet<string>) => {
    const next = new Map([...picked].filter(([id]) => keys.has(id)));
    const omitted = new Set(skipped);
    for (const row of rows) {
      const id = key(row.tag);
      if (keys.has(id)) { next.set(id, row); omitted.delete(id); }
      else if (groupOf(row) === t.fitsGroup) { omitted.add(id); }
    }
    setSkipped(omitted);
    setSelectedRows(next);
  };
  const [editing, setEditing] = useState<PatternRow | null>(null);
  const [evidence, setEvidence] = useState('');
  const [fixing, setFixing] = useState(false);
  const [from, setFrom] = useState('');
  const fromMs = new Date(from).getTime();
  const { now, settings } = useEngine();
  const invalidTime = fixing && (!Number.isFinite(fromMs) || fromMs > now());
  // Placing more tags at once than the engine's confirm_tags is checked by the person before it
  // goes (review 2026-11-29): a count that matters to the plant, never the page size.
  const [countChecked, setCountChecked] = useState(false);
  const bulk = editing === null && totalPicked > settings.confirm_tags;
  const openPlace = (row: PatternRow | null) => { setEditing(row); setCells({}); setEvidence(''); setCountChecked(false); setChanging(true); };
  const sources = view.sources.join(', ');
  const setPosition = (at: number, change: Partial<NamePattern['positions'][number]>) => {
    onPattern({ ...pattern, positions: pattern.positions.map((p, i) => (i === at ? { ...p, ...change } : p)) });
  };
  return <>
    <div className="tags-subject">
      <h2>{en.site.tabs.tags}</h2>
      <ViewTabs label={t.show} selected={show === 'fit' || show === 'misfit' ? 'waiting' : show} onSelect={onShow}
        tabs={[{ id: 'waiting', label: t.shows.waiting(view.waiting) }, { id: 'placed', label: t.shows.placed(view.placed) }, { id: 'all', label: t.shows.all(view.total) }]} />
      <div className="acts"><span>{t.ticked(totalPicked)}</span>
        <button type="button" className="linkish" disabled={placing.busy || !placing.last.length} onClick={() => { placing.undo(view); }}>{t.undo}</button>
        <button type="button" className={bannered ? 'btn-2' : 'btn'} data-primary={bannered ? undefined : true} disabled={placing.busy || !totalPicked || invalidTime} onClick={() => { openPlace(null); }}>{t.placeTags(totalPicked)}</button>
      </div>
    </div>
    <details className="tags-pattern"><summary><strong>{t.pattern}</strong> <span className="mono">{view.example}</span> {pattern.positions.map((p) => view.levels.find((level) => level.column === p.role)?.header ?? t.ignore).join(' · ')}</summary>
      <p className="help">{t.positionsOf(view.positions.length, view.patterned, view.total)}</p>
      {view.sources.length === 0 ? null : <KindsFound column={view.positions.find((c) => c.typed) ?? null} />}
      <p className="help">{t.readFrom(sources)}{view.example}</p>
      <div className="positions">
        {view.positions.map((column, at) => (
          <PositionCard key={column.values.map((v) => v.value).join(' ')} at={at} column={column} view={view} role={pattern.positions[at]?.role ?? ''} meanings={pattern.positions[at]?.meanings ?? {}}
            onRole={(role) => { setPosition(at, { role }); }}
            onMeaning={(value, meaning) => { setPosition(at, { meanings: { ...pattern.positions[at]?.meanings, [value]: meaning } }); }} />
        ))}
      </div>
    </details>
    <section className="tags-placement" aria-label={t.waiting(view.waiting)}>
      {view.missing.length > 0 && !changing ? <p className="help">{t.missingLevels(view.missing.map((level) => level.header))}</p> : null}
      {search !== '' ? <TextField id="tags-search" type="search" label={t.search} value={search} onChange={onSearch} /> : null}
      <div className="said" role="status">
        {placing.said === null ? null : placing.said.kind === 'done' ? (
          <p>{t.placed(placing.last.length)}</p>
        ) : changing ? null : <p role="alert">{placing.said.kind === 'refused' ? <MappingRefusal outcome={placing.said} /> : en.unreachable.title}</p>}
        {placing.undone > 0 ? <p className="undo-line">{t.undone(placing.undone)}</p> : null}
      </div>
      {rows.length === 0 ? <EmptyState text={t.noRows} /> : (
        <Table<PatternRow>
          density="compact"
          caption={<span className="sr-only">{t.waiting(view.waiting)}</span>}
          rows={displayed}
          rowKey={(r) => key(r.tag)}
          group={{ of: groupOf, title: (label) => <strong>{label} {en.count(groupSize(label))}</strong>, actions: (label) => {
            const items = rows.filter((row) => groupOf(row) === label);
            return label === t.suggestsGroup ? <button type="button" className="linkish" onClick={() => { setSelected(new Set([...selected, ...items.map((row) => key(row.tag))])); }}>{t.tickShown(items.length)}</button> : null;
          }, footer: (label) => {
            const count = rows.filter((row) => groupOf(row) === label).length;
            return count <= PREVIEW_ROWS ? null : <button type="button" className="linkish" aria-expanded={expanded.has(label)} onClick={() => {
              const next = new Set(expanded);
              if (next.has(label)) { next.delete(label); } else { next.add(label); }
              setExpanded(next);
            }}>{expanded.has(label) ? t.showLess : t.showMoreRows(count - PREVIEW_ROWS)}</button>;
          } }}
          select={{ selected, onChange: setSelected, label: (r) => t.select(r.name), allowed: (r) => !r.placed && groupOf(r) !== t.needsGroup, allLabel: t.selectAll }}
          columns={[
            { key: 'name', header: t.columns.name, cell: (r) => <Truncate text={r.name} mono /> },
            { key: 'place', header: show === 'placed' ? t.columns.placed : t.columns.place, cell: (r) => (r.place.length === 0 ? <span className="help">{t.nowhere}</span> : <Truncate text={r.place.join(' › ')} />) },
            { key: 'last', header: t.columns.last, cell: (r) => r.last === null ? null : <span className="figure">{r.last}</span> },
            { key: 'why', header: t.columns.why, cell: (r) => <span className="help">{groupOf(r) === t.suggestsGroup && r.confidence != null ? <span className="tag-confidence"><meter min={0} max={100} value={r.confidence} aria-label={en.model.columns.confidence} /> {t.confidencePercent(r.confidence)} </span> : null}{r.why}</span> },
            { key: 'change', header: '', cell: (r) => r.placed ? null : <button type="button" className="linkish" disabled={placing.busy} onClick={() => { openPlace(r); }}>{groupOf(r) === t.needsGroup ? t.choosePlace : t.changePlace}</button> },
          ]}
        />
      )}
      <CursorControls label={t.waiting(view.waiting)}
        previous={pages.index === 0 ? null : pages.previous}
        next={view.rows.next === null ? null : () => { if (view.rows.next !== null) { pages.next(view.rows.next); } }} />
    </section>
    <details className="tags-history"><summary>{t.history} <span className="help">{t.historyDefault}</span></summary>
      <label><input type="checkbox" checked={fixing} onChange={(e) => { setFixing(e.target.checked); }} />{en.model.groups.fixPast}</label>
      <input className="input" type="datetime-local" disabled={!fixing} aria-label={en.model.groups.fixPastFrom} value={from} onChange={(e) => { setFrom(e.target.value); }} />
      {invalidTime ? <p role="alert">{en.model.groups.fixPastFuture}</p> : null}
    </details>
    {changing ? (
      <ConfirmDialog
        title={editing ? t.changeTitle : t.placeTitle(totalPicked)}
        body={editing ? t.changeBody(1) : t.placeBody}
        confirmLabel={t.placeTags(editing ? 1 : totalPicked)}
        cancelLabel={t.cancel}
        busy={placing.busy}
        disabled={invalidTime || (view.evidence.length > 0 && !evidence) || (editing !== null && !Object.values(cells).some((value) => value.trim())) || (bulk && !countChecked)}
        onCancel={() => { setChanging(false); }}
        onConfirm={() => {
          const filled: Record<string, string> = {};
          for (const [level, value] of Object.entries(cells)) { if (value.trim() !== '') { filled[level] = value.trim(); } }
          const targets = editing ? [editing.tag] : allFits && !extras.length ? null : allFits ? extras : chosen;
          placing.place(view, pattern, targets, filled, evidence, fixing ? fromMs : undefined, !editing && allFits ? skipped : new Set(), !editing && allFits, () => { setChanging(false); clear(); });
        }}
      >
        {placing.said?.kind === 'refused' ? <p role="alert"><MappingRefusal outcome={placing.said} /></p> : null}
        {bulk ? <label className="check"><input type="checkbox" checked={countChecked} onChange={(e) => { setCountChecked(e.target.checked); }} />{t.countCheck(totalPicked)}</label> : null}
        {view.evidence.length > 0 ? <label>{t.checking}<Select value={evidence} onChange={(e) => { setEvidence(e.target.value); }}><option value="">{t.chooseCheck}</option>{view.evidence.filter((e) => !e.needs_shift).map((e) => <option key={e.id} value={e.id}>{e.label}</option>)}</Select></label> : null}
        {editing && view.levels.map((level) => (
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
  const wordOf = useConceptLabels();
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
            {v.measure === null ? null : <span className="position-measure" title={v.measure.reason}><Truncate text={t.measureOf(wordOf(v.measure.measure), v.measure.unit)} /></span>}
          </div>
        ))}
      </div>
      {long ? <button type="button" className="linkish" aria-expanded={all} onClick={() => { setAll(!all); setFind(''); }}>{all ? t.showFewer(settings.card_values) : t.showAll(column.values.length)}</button> : null}
      {column.not_shown > 0 ? <p className="help">{t.more(column.not_shown)}</p> : null}
    </div>
  );
}
