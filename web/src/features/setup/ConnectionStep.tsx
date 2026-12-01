import type { ReactNode } from 'react';
// Sources (step 3) and Outputs (step 5), v27: this site's list, Add always there (network
// the adapters as package cards), settings opening in place under their row,
// each drawn from its package's declared fields. One component for both directions; only
// sources browse for points.
// Every change is one edit of the engine-held draft; a secret goes straight to the engine's
// secret store and is never shown again.
import { Button } from '../../components/Button';
import { useContext, useEffect, useRef, useState } from 'react';
import type { AdapterChoice, Direction, DraftCertificate, DraftConnection, FlowsView, FoundPoint, SetupDraftView, SetupEdit, SetupField } from '../../api/types';
import { useEngine, usePoll } from '../../app/engine';
import { DraftCanLeave, useMarkDraft } from '../../app/dirtyDraft';
import { Show } from '../../app/Polled';
import { CursorControls } from '../../components/CursorControls';
import { Catalogue, type CatalogueItem } from '../../components/Catalogue';
import { AdapterIcon } from '../../components/AdapterIcon';
import { StatusBadge } from '../../components/StatusBadge';
import { Select } from '../../components/Select';
import { Table } from '../../components/Table';
import { TECHNICAL, TextField } from '../../components/TextField';
import { tone } from '../../components/State';
import { outputFlowLive, sourceFlowLive, type LiveState } from '../../app/liveState';
import { Truncate } from '../../components/Truncate';
import { InlineAsk } from '../../components/InlineAsk';
import { useTextDraft } from '../../app/textDraft';
import { en } from '../../strings/en';
import { useUrlState } from '../../app/url';
import { StepFoot } from './StepPage';
import { useDraftEdit, type DraftEdit } from './useDraftEdit';

const t = en.setup;

// The repository also serves historical digest pins. A connection chooses an ID and version.
function packageKey(adapter: Pick<AdapterChoice, 'id' | 'version'>): string {
  return JSON.stringify([adapter.id, adapter.version]);
}

export function ConnectionStep({ direction, view, reload, back, onDone, label, ready }: {
  readonly direction: Direction;
  readonly view: SetupDraftView;
  readonly reload: () => void;
  readonly back: () => void;
  readonly onDone: () => void;
  readonly label: string;
  /** Whether the step has what it needs to go on. */
  readonly ready: boolean;
}) {
  const [choices] = usePoll((client, signal) => client.setupChoices(signal), 'setup_choices');
  // The packages that came with Kyubi: which this box's role suggests (each card's own data).
  const [bundled] = usePoll((client, signal) => client.packages(signal), 'packages');
  const byCard = new Set(bundled.kind === 'ready' ? bundled.data.bundled.filter((b) => b.suggested).map((b) => b.id) : []);
  const edit = useDraftEdit(view, reload);
  const connections = direction === 'in' ? view.draft.sources : view.draft.outputs;
  // Site › In sends a configured source here to change it: its settings open, and the engine
  // brings it into the draft once (the address then forgets it).
  const [change, setChange] = useUrlState('change');
  const [open, setOpen] = useState<string | null>(change === '' ? null : change);
  useEffect(() => {
    if (change === '' || edit.busy) {
      return;
    }
    if (!connections.some((c) => c.id === change)) {
      edit.submit({ edit: 'open', id: change }, () => undefined);
    }
    setChange('', true);
  }, [change, connections, edit, setChange]);
  const canLeave = useContext(DraftCanLeave);
  const [adding, setAdding] = useState<string | null>(null);
  const [picked, setPicked] = useState<readonly string[]>([]);
  const [configuring, setConfiguring] = useState(false);
  const [discovering, setDiscovering] = useState<string | null>(null);
  const openedTest = connections.find((connection) => connection.id === open)?.test;
  const showsSourceRefusal = direction === 'in' && openedTest?.ok === false
    && openedTest.cause !== null && edit.problem?.includes(t.testRefused(openedTest.cause)) === true;
  const { settings } = useEngine();
  // What each running connection is doing now (the flows read side): connected, its rate.
  const [flowsState] = usePoll((client, signal) => client.flows(signal), 'flows');
  const flows = flowsState.kind === 'ready' ? flowsState.data : null;
  return (
    <Show state={choices}>
      {(offer) => {
        // The chosen template's typical packages come first, marked; the rest keep their order.
        const template = offer.templates.find((x) => x.id === view.draft.template) ?? null;
        const typical = new Set(direction === 'in' ? (template?.sources ?? []) : (template?.outputs ?? []));
        const packages = offer.adapters.filter((p) => p.direction === direction).sort((a, b) => Number(typical.has(b.id)) - Number(typical.has(a.id)));
        const installed = new Map(packages.map((p) => [packageKey(p), p]));
        const available = bundled.kind === 'ready' ? bundled.data.bundled.filter((p) =>
          (direction === 'out' ? p.group === 'out' : p.group !== 'out') && !p.installed && !installed.has(packageKey(p))) : [];
        const cards = new Map(bundled.kind === 'ready' ? bundled.data.bundled.filter((p) => p.title.trim() !== '').map((p) => [packageKey(p), p.title]) : []);
        const items: CatalogueItem[] = [
          ...packages.map((p) => ({
            id: packageKey(p), title: cards.get(packageKey(p)) ?? p.setup.label, line: p.setup.description, icon: p.presentation?.icon,
            category: p.presentation?.group ?? t.adapters(direction, packages.length), badge: t.pkgVersion(p.version),
            suggested: typical.has(p.id) ? 0 : byCard.has(p.id) ? 1 : null, words: p.presentation?.tags,
          })),
          ...available.map((p) => ({
            id: packageKey(p), title: p.title || p.id, line: p.description, icon: p.icon, words: p.tags,
            category: p.section === '' ? p.group : p.section, badge: t.availableVersion(p.version), suggested: null,
          })),
        ];
        const selected = picked.filter((id) => installed.has(id));
        const packOf = (c: DraftConnection) => packages.find((p) => p.id === c.adapter && p.version === c.version) ?? null;
        const newPack = installed.get(adding ?? '') ?? null;
        const form = newPack && <NewConnection key={packageKey(newPack)} direction={direction}
          pack={newPack} taken={[...view.draft.sources, ...view.draft.outputs].map((c) => c.id)} edit={edit}
          onAdded={(connected) => {
            const rest = selected.filter((key) => key !== adding);
            setPicked(rest);
            setAdding(configuring ? rest[0] ?? null : null);
            if (connected !== null) { setOpen((current) => current ?? connected); setDiscovering(connected); }
          }}
          onCancel={() => { if (canLeave()) { setAdding(null); setConfiguring(false); } }} />;
        return (
          <div className="step-form">
            <section className="plate added" aria-labelledby={`site-${direction}`}>
              <h3 id={`site-${direction}`} className="plate-title">{t.thisSite(connections.length)}</h3>
              {connections.length === 0 ? <p className="help">{direction === 'in' ? t.noneYet('in') : t.nothingLeaves}</p> : null}
              <ul className="plain added-list">
                {connections.map((c) => {
                  const pack = packOf(c);
                  const isOpen = open === c.id;
                  return (
                    <li key={c.id}>
                      <div className="added-row" data-open={isOpen}>
                        <AdapterIcon paths={pack?.presentation?.icon} />
                        <span className="added-name"><strong><Truncate text={c.id} /></strong><small><Truncate text={pack?.setup.label ?? c.adapter} /></small></span>
                        <LiveState connection={c} direction={direction} flows={flows} />
                        {isOpen
                          ? <button type="button" className="linkish" aria-label={t.remove(c.id)} onClick={() => { if (!canLeave()) { return; } edit.submit({ edit: 'remove', id: c.id }, () => { setOpen(null); }); }}>{t.removeLabel}</button>
                          : <button type="button" className="linkish" aria-label={t.editOf(c.id)} onClick={() => { if (canLeave()) { setAdding(null); setOpen(c.id); } }}>{t.edit}</button>}
                      </div>
                      {isOpen ? <Connection key={c.id} connection={c} direction={direction} pack={pack} edit={edit} finishDiscovery={discovering === c.id ? () => { setDiscovering(null); setOpen(null); } : undefined} /> : null}
                    </li>
                  );
                })}
              </ul>
            </section>
            <section className={direction === 'in' ? 'add-side' : 'plate add-side'} aria-labelledby={`add-${direction}`}>
              <div className="add-head">
                <h3 id={`add-${direction}`} className="plate-title">{t.addSide(direction)}</h3>
              </div>
              <h4 className="caption">{t.adapters(direction, items.length)}</h4>
              {items.length === 0 ? (
                <p className="help">{t.noPackages(direction)}</p>
              ) : (
                <Catalogue
                  grouped id={`adapters-${direction}`}
                  label={t.adapters(direction, items.length)}
                  size={settings.page_items}
                  selected={null}
                  onPick={() => undefined}
                  // Individual Add opens at the card. A selection uses the shared form below the catalogue.
                  // Add closes any open panel when it starts; the add's end closes only its own form,
                  // never a panel a person opened while the add was still sending its settings.
                  action={{ selection: { checked: (id) => installed.has(id) ? selected.includes(id) : null,
                    toggle: (id) => { if (configuring && !canLeave()) { return; } if (configuring) { setAdding(null); } setConfiguring(false); setPicked((old) => old.includes(id) ? old.filter((key) => key !== id) : [...old, id]); } },
                    label: (item) => installed.has(item.id) ? en.catalogue.add : t.howToInstall, run: (id) => { if (!canLeave()) { return; } edit.clear(); setConfiguring(false); setOpen(null); setAdding(adding === id ? null : id); }, busy: edit.busy, running: adding,
                    open: configuring ? null : newPack === null ? (adding !== null && available.some((p) => packageKey(p) === adding) ? { id: adding, panel: <p>{t.modifyToAdd}</p> } : null) : { id: packageKey(newPack), panel: form } }}
                  items={items}
                />
              )}
            </section>
            {configuring && form}
            {selected.length > 0 && <div className="step-foot">
              <span>{en.list([String(selected.length), ...selected.map((id) => cards.get(id) ?? installed.get(id)?.setup.label ?? id)])}</span>
              <Button className="btn-2" disabled={edit.busy} onClick={() => { if (!configuring || canLeave()) { if (configuring) { setAdding(null); } setPicked([]); setConfiguring(false); } }}>{t.clearSelection}</Button>
              <Button className="btn" disabled={edit.busy} onClick={() => {
                if (canLeave()) { edit.clear(); setConfiguring(true); setOpen(null); setAdding(selected[0] ?? null); }
              }}>{t.connectSelected}</Button>
            </div>}
            <StepFoot back={back} label={label} disabled={!ready} busy={edit.busy} problem={newPack === null && !showsSourceRefusal ? edit.problem : null} onGo={onDone} />
          </div>
        );
      }}
    </Show>
  );
}

/** A connection of this site as it is now: running ones say connected or not, their rate and
 * their tags (the flows read side); one not running yet says how its test went. */
function LiveState({ connection, direction, flows }: { readonly connection: DraftConnection; readonly direction: Direction; readonly flows: FlowsView | null }) {
  const { now, settings } = useEngine();
  const source = direction === 'in' ? flows?.sources.find((f) => f.source === connection.id) ?? null : null;
  const output = direction === 'out' ? flows?.outputs.find((f) => f.output === connection.id) ?? null : null;
  if (source === null && output === null) {
    return <TestState connection={connection} direction={direction} />;
  }
  const tags = connection.points.length;
  // The same states as Site and Home (app/liveState.ts): reading or sending only from a fresh
  // delivery; nothing delivered yet is said so, never "sending".
  const state: LiveState = source !== null ? sourceFlowLive(source, now(), settings.stale_after_ms) : output === null ? 'unknown' : outputFlowLive(output);
  const rate = source !== null ? (source.window_s > 0 ? source.window_readings / source.window_s : null) : output?.records_per_second ?? null;
  const words = { flowing: direction === 'in' ? t.live.reading : t.live.sending, stale: t.live.late, down: t.live.down, held: t.live.held, off: t.live.off, unknown: t.live.noDelivery } as const;
  const toneOf = { flowing: 'ok', stale: 'warn', down: 'fault', held: 'fault', off: 'none', unknown: 'none' } as const;
  return <span className="live-state">
    <StatusBadge tone={toneOf[state]} label={words[state]} />
    <span className="help">{t.live.line(rate, tags)}</span>
  </span>;
}

function TestState({ connection, direction }: { readonly connection: DraftConnection; readonly direction: Direction }) {
  const test = connection.test;
  if (test === null) {
    return <StatusBadge tone="none" label={t.notTested} />;
  }
  return test.ok ? <StatusBadge tone="ok" label={direction === 'in' ? t.reading : t.checked} /> : <StatusBadge tone="fault" label={t.refusedTest} />;
}

/** A package picked from the cards, before it is part of the site: it needs a name first. */
/** A free name for a new connection of this package: its short name and the next number. */
export function freeName(pack: AdapterChoice, taken: readonly string[]): string {
  const stem = pack.id.replace(/^(kyubi|native)-/u, '').replace(/-(native|in|out)$/u, '').replace(/[^a-z0-9-]/gu, '') || 'source';
  let n = 1;
  while (taken.includes(`${stem}-${String(n)}`)) { n += 1; }
  return `${stem}-${String(n)}`;
}

/** The package's settings in groups a person reads (from the field kinds): how to reach it,
 * then how to log in. */
function groups(fields: readonly SetupField[]): readonly { readonly title: string; readonly fields: readonly SetupField[] }[] {
  return [
    { title: t.groupConnection, fields: fields.filter((f) => f.kind.type !== 'reference') },
    { title: t.groupLogin, fields: fields.filter((f) => f.kind.type === 'reference') },
  ].filter((g) => g.fields.length > 0);
}

/** Adding one: ONE panel at the card that was clicked, with the name (filled, changeable) and
 * every setting the package declares; Test and Add to site at its foot. On success it closes
 * into this site's row; nothing is left open. */
export function splitSourceFields(fields: readonly SetupField[]) {
  return {
    essentials: fields.filter((field) => field.essential ?? (field.required && field.default === null)),
    advanced: fields.filter((field) => !(field.essential ?? (field.required && field.default === null))),
  };
}

function NewConnection({ direction, pack, taken, edit, onAdded, onCancel }: {
  readonly direction: Direction;
  readonly pack: AdapterChoice;
  readonly taken: readonly string[];
  readonly edit: DraftEdit;
  readonly onAdded: (connected: string | null) => void;
  readonly onCancel: () => void;
}) {
  const [name, setName] = useState(() => freeName(pack, taken));
  const fields = pack.setup.fields;
  const [invalid, setInvalid] = useState<Record<string, boolean>>({});
  const [values, setValues] = useState<Record<string, string>>(() => Object.fromEntries(fields.filter((f) => f.kind.type !== 'reference' && !isFileField(f)).map((f) => [f.id, f.default ?? ''])));
  const hasInvalid = Object.values(invalid).some(Boolean) || fields.some((field) => listProblem(field, values[field.id] ?? '') !== null);
  const [secrets, setSecrets] = useState<Record<string, string>>({});
  const [pems, setPems] = useState<Record<string, string>>({});
  const local = name !== freeName(pack, taken) || Object.entries(values).some(([id, value]) => value !== (fields.find((field) => field.id === id)?.default ?? ''));
  useMarkDraft('new-connection', local || Object.keys(secrets).length > 0 || Object.keys(pems).length > 0);
  const first = useRef<HTMLDivElement>(null);
  // Focus the first field where the panel opened; the page stays where it is.
  useEffect(() => { first.current?.querySelector<HTMLInputElement>('input, select, textarea')?.focus({ preventScroll: true }); }, []);
  const id = name.trim();
  const missing = fields.some((f) => f.required && f.kind.type !== 'reference' && (isFileField(f) ? (pems[f.id] ?? '') === '' : (values[f.id] ?? '').trim() === ''));
  const edits = (test: boolean): SetupEdit[] => {
    const set = Object.fromEntries(Object.entries(sendable(fields, values)).filter(([, v]) => v !== ''));
    const out: SetupEdit[] = [{ edit: 'add', direction, id, adapter: pack.id, version: pack.version }];
    if (Object.keys(set).length > 0) { out.push({ edit: 'settings', id, values: set }); }
    for (const [field, value] of Object.entries(secrets)) {
      if (value !== '') { out.push({ edit: 'secret', id, field, value }); }
    }
    for (const [field, pem] of Object.entries(pems)) {
      if (pem !== '') { out.push({ edit: 'certificate', id, field, pem }); }
    }
    if (test) {
      out.push({ edit: 'test', id });
      if (direction === 'in') { out.push({ edit: 'browse', id }); }
    }
    return out;
  };
  const go = (test: boolean) => {
    if (id === '' || missing || hasInvalid) { return; }
    const discover = test && direction === 'in';
    edit.chain(edits(test), () => { onAdded(discover ? id : null); }, discover ? () => { onAdded(id); } : undefined);
  };
  const { essentials, advanced } = splitSourceFields(fields);
  const drawFields = (section: readonly SetupField[]) => groups(section).map((g) => (
        <fieldset key={g.title} className="field-group">
          <legend className="caption">{g.title}</legend>
          <div className="field-grid">
            {g.fields.map((f) => (isFileField(f)
              ? <CertificateField key={f.id} id={`new-${direction}-${f.id}`} field={f} kept={null} picked={(pems[f.id] ?? '') !== ''} busy={edit.busy} upload={(pem) => { edit.clear(); setPems({ ...pems, [f.id]: pem }); }} />
              : f.kind.type === 'reference'
              ? <div key={f.id} className="secret"><TextField id={`new-${direction}-${f.id}`} label={<Truncate text={plainLabel(f.label)} />} type="password" autoComplete="new-password" value={secrets[f.id] ?? ''} onChange={(v) => { edit.clear(); setSecrets({ ...secrets, [f.id]: v }); }} /><p className="help">{t.secretNote}</p></div>
              : <Field key={f.id} id={`new-${direction}-${f.id}`} field={f} onInvalid={(v) => { setInvalid((old) => ({ ...old, [f.id]: v })); }} value={values[f.id] ?? ''} onChange={(v) => { edit.clear(); setValues({ ...values, [f.id]: v }); }} />))}
          </div>
        </fieldset>
      ));
  return (
    <div className={direction === 'in' ? 'new-connection source-connect' : 'cfgbox new-connection'} aria-label={direction === 'in' ? t.newSource : t.newOutput} role="group" ref={first}>
      <div className="field-grid">
        <TextField id={`new-${direction}`} label={t.connectionName(direction)} value={name} onChange={(v) => { edit.clear(); setName(v); }} required technical />
      </div>
      {direction === 'out' ? drawFields(fields) : <>
        {drawFields(essentials)}
        {advanced.length === 0 ? null : <details className="more-settings">
          <summary>{t.sourceAdvanced(advanced.length)}</summary>
          {drawFields(advanced)}
        </details>}
      </>}
      <div className="cfg-acts">
        <button type="button" className="linkish" onClick={onCancel}>{t.cancel}</button>
        <span className="acts">
          <Button className="btn-2" disabled={id === '' || missing || hasInvalid || edit.busy} busy={edit.running === 'test'} onClick={() => { go(true); }}>{direction === 'in' ? t.test : t.check}</Button>
          <Button className="btn" data-primary disabled={id === '' || missing || hasInvalid || edit.busy} busy={edit.busy && edit.running !== 'test'} onClick={() => { go(false); }}>{t.addToSite}</Button>
        </span>
      </div>
      {edit.problem === null ? null : <p className="field-problem" role="alert">{edit.problem}</p>}
    </div>
  );
}

/** A declared text-entry list uses the existing line editor. Object lists keep their objects. */
export function isListField(field: SetupField): boolean {
  return field.kind.type === 'list' && field.kind.element === 'string';
}

/** Entries typed as lines or pasted as an array; malformed/mixed arrays never become strings. */
export function typedLines(text: string): string[] | null {
  if (text.trim().startsWith('[')) {
    try {
      const parsed: unknown = JSON.parse(text);
      return Array.isArray(parsed) && parsed.every((entry) => typeof entry === 'string') ? parsed : null;
    } catch { return null; }
  }
  return text.split(/\r\n|\r|\n/u).filter((line, at, all) => !(line === '' && at === all.length - 1));
}

/** Canonical transport text, preserving entries exactly; invalid input remains an edit. */
export function asList(value: string): string | null {
  const entries = typedLines(value);
  return entries === null ? null : JSON.stringify(entries);
}

/** Safe display: objects/numbers are never coerced into line entries. */
export function linesOf(value: string): string[] {
  if (value === '') { return []; }
  try {
    const parsed: unknown = JSON.parse(value);
    return Array.isArray(parsed) && parsed.every((entry) => typeof entry === 'string') ? parsed : [value];
  } catch { return [value]; }
}

/** Why a line cannot be an entry. Uniqueness comes from the package declaration. */
export function lineProblems(lines: readonly string[], unique: boolean): string[] {
  const seen = new Set<string>();
  return lines.flatMap((line, at) => {
    const why = line === '' ? t.lineEmpty : line.trim() !== line ? t.lineSpaces
      : /\p{Cc}/u.test(line) ? t.listStrings : unique && seen.has(line) ? t.lineTwice : null;
    seen.add(line);
    return why === null ? [] : [t.lineProblem(at + 1, why)];
  });
}

/** Validate without changing the person's text; the engine repeats the declared shape check. */
export function listProblem(field: SetupField, value: string): string | null {
  if (field.kind.type !== 'list' || value === '') { return null; }
  if (value.length > field.max_bytes) { return t.listBytes(field.max_bytes); }
  if (field.kind.element === 'string') {
    const entries = typedLines(value);
    if (entries === null) { return t.listStrings; }
    const encoded = JSON.stringify(entries);
    if (new TextEncoder().encode(encoded).length > field.max_bytes) { return t.listBytes(field.max_bytes); }
    return lineProblems(entries, field.kind.unique)[0] ?? null;
  }
  try {
    const parsed: unknown = JSON.parse(value);
    if (!Array.isArray(parsed) || !parsed.every((entry) => typeof entry === 'object' && entry !== null && !Array.isArray(entry))) {
      return t.listObjects;
    }
    if (new TextEncoder().encode(value).length > field.max_bytes) { return t.listBytes(field.max_bytes); }
    // Keep object bytes verbatim: parsing must not round large integers or rewrite their fields.
    return null;
  } catch { return t.listObjects; }
}

/** Only explicitly declared string lists are serialized as lines, never prose/default samples. */
export function sendable(fields: readonly SetupField[], values: Readonly<Record<string, string>>): Record<string, string> {
  const lists = new Map(fields.filter(isListField).map((field) => [field.id, field]));
  return Object.fromEntries(Object.entries(values).map(([key, value]) => {
    const field = lists.get(key);
    return [key, field !== undefined && value !== '' && listProblem(field, value) === null ? asList(value) ?? value : value];
  }));
}

function ListField({ id, field, value, onChange }: { readonly id: string; readonly field: SetupField; readonly value: string; readonly onChange: (v: string) => void }) {
  const [shown, setShown] = useState(() => ({ source: value, text: linesOf(value).join('\n') }));
  if (shown.source !== value) { setShown({ source: value, text: linesOf(value).join('\n') }); }
  const text = shown.source === value ? shown.text : linesOf(value).join('\n');
  const lines = text.length <= field.max_bytes ? typedLines(text) : null;
  const problem = listProblem(field, text);
  return (
    <div className="field-with-help">
      <label htmlFor={id}><Truncate text={field.label} /></label>
      <textarea id={id} className="input" {...TECHNICAL} rows={Math.min(LIST_ROWS.most, Math.max(LIST_ROWS.least, (lines?.length ?? 0) + 1))} value={text} required={field.required}
        aria-invalid={problem !== null} aria-describedby={problem === null ? `${id}-help` : `${id}-help ${id}-problem`}
        onChange={(e) => {
          const raw = e.target.value;
          const next = raw.length > field.max_bytes ? raw : asList(raw) ?? raw;
          setShown({ source: next, text: raw });
          onChange(next);
        }} />
      <p id={`${id}-help`} className="help">{t.onePerLine} {field.help}</p>
      {problem === null ? null : <p id={`${id}-problem`} className="field-problem" role="alert">{problem}</p>}
    </div>
  );
}

/** Units a duration is typed in: the value is still sent in milliseconds, as declared. */
const MS_PER_S = 1000;
const S_PER_MIN = 60;
const MIN_PER_H = 60;
const DURATION_UNITS = [['ms', 1], ['s', MS_PER_S], ['min', MS_PER_S * S_PER_MIN], ['h', MS_PER_S * S_PER_MIN * MIN_PER_H]] as const;
/** A list box grows with its lines, between these. */
const LIST_ROWS = { least: 2, most: 8 } as const;

/** A duration in words: "1 minute", "86,400,000 ms" reads "24 hours". */
export function inWords(ms: number): string {
  const unit = [...DURATION_UNITS].reverse().find(([, by]) => ms >= by && ms % by === 0) ?? DURATION_UNITS[0];
  return t.duration(ms / unit[1], unit[0]);
}

export function durationMillis(text: string, multiplier: number, min: number, max: number): number | null {
  const trimmed = text.trim();
  if (!/^(?:\d+(?:\.\d*)?|\.\d+)$/u.test(trimmed)) { return null; }
  const ms = Math.round(Number(trimmed) * multiplier);
  return Number.isSafeInteger(ms) && ms >= min && ms <= max ? ms : null;
}

export function DurationField({ id, field, min, max, value, onChange, onInvalid }: {
  readonly id: string; readonly field: SetupField; readonly min: number; readonly max: number; readonly value: string;
  readonly onChange: (v: string) => void; readonly onInvalid: (invalid: boolean) => void;
}) {
  const ms = value === '' ? null : Number(value);
  const start = ms === null || !Number.isFinite(ms) ? DURATION_UNITS[0] : ([...DURATION_UNITS].reverse().find(([, by]) => ms >= by && ms % by === 0) ?? DURATION_UNITS[0]);
  const [unit, setUnit] = useState<string>(start[0]);
  const [raw, setRaw] = useState(() => ms === null ? '' : String(ms / start[1]));
  const by = DURATION_UNITS.find(([u]) => u === unit)?.[1] ?? 1;
  const effective = durationMillis(raw, by, min, max);
  const invalid = raw.trim() === '' ? field.required : effective === null;
  const update = (text: string, multiplier: number) => {
    const next = durationMillis(text, multiplier, min, max);
    const empty = text.trim() === '';
    onInvalid(empty ? field.required : next === null);
    if (empty) { onChange(''); }
    else if (next !== null) { onChange(String(next)); }
  };
  useMarkDraft(`duration:${id}`, invalid && raw.trim() !== '');
  return (
    <div className="field-with-help">
      <label htmlFor={id}><Truncate text={field.label} /></label>
      <span className="duration">
        <input id={id} className="input" inputMode="decimal" {...TECHNICAL} value={raw} required={field.required}
          aria-invalid={invalid} aria-describedby={`${id}-effective`}
          onChange={(e) => { const text = e.target.value; setRaw(text); update(text, by); }} />
        <Select aria-label={t.unitOf(field.label)} value={unit} onChange={(e) => {
          const next = DURATION_UNITS.find(([u]) => u === e.target.value) ?? DURATION_UNITS[0];
          setUnit(next[0]);
          const converted = effective === null ? raw : String(effective / next[1]);
          setRaw(converted);
          update(converted, next[1]);
        }}>
          {DURATION_UNITS.map(([u]) => <option key={u} value={u}>{t.durationUnit(u)}</option>)}
        </Select>
      </span>
      <p className="help">{[field.help, t.durationRange(inWords(min), inWords(max))].filter((x) => x !== '').join(' ')}</p>
      <p id={`${id}-effective`} className={invalid ? 'field-problem' : 'help'}>{invalid ? t.invalidDuration : effective === null ? '' : t.effectiveDuration(inWords(effective))}</p>
    </div>
  );
}

/** A field that takes a file the package reads (its own words say PEM): uploaded, never typed as a
 * path the service could not read. */
export function isFileField(field: SetupField): boolean {
  return field.kind.type === 'text' && /\bPEM\b/u.test(`${field.label} ${field.help}`);
}

/** Upload a certificate (or key): the file is read here, sent to the engine, which keeps it where
 * the service reads it; what it names and until when is shown once kept. */
function CertificateField({ id, field, kept, picked = false, busy, upload }: {
  readonly id: string;
  readonly field: SetupField;
  readonly kept: DraftCertificate | null;
  readonly picked?: boolean;
  readonly busy: boolean;
  readonly upload: (pem: string) => void;
}) {
  const { now } = useEngine();
  const [problem, setProblem] = useState<string | null>(null);
  // The file this person chose here; the engine keeps what it certifies, not the name.
  const [fileName, setFileName] = useState<string | null>(null);
  // Once a file is there, its summary takes the upload's place; Replace opens the upload again.
  const [replacing, setReplacing] = useState(false);
  const read = (file: File | undefined) => {
    if (file === undefined) { return; }
    void file.text().then((text) => {
      if (!text.trim().startsWith('-----BEGIN ')) { setProblem(t.notPem); return; }
      setProblem(null);
      setFileName(file.name);
      setReplacing(false);
      upload(text);
    });
  };
  const has = kept !== null || picked;
  const summary = kept === null
    ? t.certificateChosen(fileName)
    : kept.not_after_ms === null ? t.keyKept(kept.by, en.at24(kept.at_ms, now())) : t.certificateKept(kept.subject, en.at24(kept.not_after_ms, now()));
  return (
    <div className="field certificate">
      <span className="caption" id={`${id}-label`}>{field.label}</span>
      {has && !replacing ? (
        <div className="certificate-summary">
          <p>{fileName === null || kept === null ? null : <Truncate text={fileName} mono />}<Truncate text={summary} /></p>
          <button type="button" className="btn-2" disabled={busy} onClick={() => { setReplacing(true); }}>{t.replace}</button>
        </div>
      ) : <>
        <span className="acts">
          <label className="btn-2 upload-file">
            {t.uploadCertificate}
            <input id={id} type="file" className="sr-only" accept=".pem,.crt,.cer,.key" aria-labelledby={`${id}-label`} disabled={busy} onChange={(e) => { read(e.target.files?.[0]); }} />
          </label>
          {replacing ? <button type="button" className="linkish" onClick={() => { setReplacing(false); }}>{t.keepFile}</button> : null}
        </span>
        <p className="help">{field.help}</p>
      </>}
      {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
    </div>
  );
}

/** A secret's label in plain words: "User name reference" reads "User name". */
export function plainLabel(label: string): string {
  return label.replace(/\s+reference$/iu, '');
}

function Connection({ connection, direction, pack, edit, finishDiscovery }: {
  readonly connection: DraftConnection;
  readonly direction: Direction;
  readonly pack: AdapterChoice | null;
  readonly edit: DraftEdit;
  readonly finishDiscovery?: (() => void) | undefined;
}) {
  const { now } = useEngine();
  const fields = pack?.setup.fields ?? [];
  const plain = fields.filter((f) => f.kind.type !== 'reference' && !isFileField(f));
  // What a person must fill is shown; optional settings wait behind More settings.
  const files = fields.filter(isFileField);
  const editable = [...plain, ...files];
  const sourceFields = splitSourceFields(editable);
  const asked = direction === 'in' ? sourceFields.essentials : editable.filter((field) => field.required);
  const more = direction === 'in' ? sourceFields.advanced : editable.filter((field) => !field.required);
  const secret = fields.filter((f) => f.kind.type === 'reference');
  const shown = (k: string) => connection.values[k] ?? plain.find((f) => f.id === k)?.default ?? '';
  const [invalid, setInvalid] = useState<Record<string, boolean>>({});
  const [values, setValues] = useState<Record<string, string>>(() => Object.fromEntries(plain.map((f) => [f.id, shown(f.id)])));
  const hasInvalid = Object.values(invalid).some(Boolean) || plain.some((field) => listProblem(field, values[field.id] ?? '') !== null);
  // What each field held when this person began (UX-03): only fields they changed are sent; a
  // field they left follows the draft; a field the draft changed under their edit is a conflict.
  const [base, setBase] = useState<Record<string, string>>(() => Object.fromEntries(plain.map((f) => [f.id, shown(f.id)])));
  const touched = (k: string) => (values[k] ?? '') !== (base[k] ?? '');
  const followed = plain.filter((f) => !touched(f.id) && (values[f.id] ?? '') !== shown(f.id)).map((f) => f.id);
  // A field the draft now holds as this person has it (their save went in) starts again from there.
  const synced = plain.filter((f) => touched(f.id) && shown(f.id) === (values[f.id] ?? '')).map((f) => f.id);
  if (followed.length > 0 || synced.length > 0) {
    const next = Object.fromEntries([...followed, ...synced].map((k) => [k, shown(k)]));
    setValues({ ...values, ...next });
    setBase({ ...base, ...next });
  }
  const conflicts = plain.filter((f) => touched(f.id) && shown(f.id) !== (base[f.id] ?? '') && shown(f.id) !== (values[f.id] ?? ''));
  const mine = sendable(plain, values);
  const changed = Object.fromEntries(Object.entries(mine).filter(([k, v]) => touched(k) && (connection.values[k] ?? '') !== v));
  const dirty = Object.keys(changed).length > 0 && conflicts.length === 0;
  useMarkDraft('connection-settings', dirty || conflicts.length > 0);
  const test = connection.test;
  const refused = direction === 'in' && test !== null && !test.ok;
  const refusedField = refused ? test.field : null;
  const save = () => { if (!hasInvalid) { edit.submit({ edit: 'settings', id: connection.id, values: changed }, () => undefined); } };
  const run = (what: 'test' | 'browse') => {
    if (hasInvalid) { return; }
    const edits: SetupEdit[] = [];
    if (dirty) { edits.push({ edit: 'settings', id: connection.id, values: changed }); }
    edits.push({ edit: what, id: connection.id });
    if (direction === 'in' && what === 'test') { edits.push({ edit: 'browse', id: connection.id }); }
    edit.chain(edits, () => undefined);
  };
  const withFieldNotice = (field: SetupField, input: ReactNode) =>
    <div key={field.id} className="source-field" {...tone(refusedField === field.id ? 'fault' : null)}>{input}</div>;
  return (
    <section className={direction === 'in' ? 'source-connect' : 'cfgbox'} aria-label={t.settingsOf(connection.id)}>
      {pack === null ? <p className="help">{t.noPackages(direction)}</p> : null}
      <div className="field-grid">
        {asked.map((f) => withFieldNotice(f, isFileField(f)
          ? <CertificateField key={f.id} id={`${connection.id}-${f.id}`} field={f} kept={connection.certificates[f.id] ?? null} busy={edit.busy} upload={(pem) => { edit.submit({ edit: 'certificate', id: connection.id, field: f.id, pem }, () => undefined); }} />
          : <Field key={f.id} id={`${connection.id}-${f.id}`} field={f} connection={connection.id} onInvalid={(v) => { setInvalid((old) => ({ ...old, [f.id]: v })); }} value={values[f.id] ?? ''} onChange={(v) => { edit.clear(); setValues({ ...values, [f.id]: v }); }} />))}
        {secret.map((f) => withFieldNotice(f, <Secret connection={connection} field={f} edit={edit} />))}
      </div>
      {more.length === 0 ? null : (
        <details className="more-settings" open={more.some((field) => field.id === refusedField) || undefined}>
          <summary>{direction === 'in' ? t.sourceAdvanced(more.length) : t.moreSettings(more.length)}</summary>
          <div className="field-grid">
            {more.map((f) => withFieldNotice(f, isFileField(f)
              ? <CertificateField key={f.id} id={`${connection.id}-${f.id}`} field={f} kept={connection.certificates[f.id] ?? null} busy={edit.busy} upload={(pem) => { edit.submit({ edit: 'certificate', id: connection.id, field: f.id, pem }, () => undefined); }} />
              : <Field key={f.id} id={`${connection.id}-${f.id}`} field={f} connection={connection.id} onInvalid={(v) => { setInvalid((old) => ({ ...old, [f.id]: v })); }} value={values[f.id] ?? ''} onChange={(v) => { edit.clear(); setValues({ ...values, [f.id]: v }); }} />))}
          </div>
        </details>
      )}
      {conflicts.map((f) => (
        <div key={f.id} className="conflict" role="alert" {...tone('warn')}>
          <p>{t.conflictOn(f.label)}</p>
          <dl className="facts">
            <dt>{t.conflictWas}</dt><dd className="mono">{base[f.id] ?? ''}</dd>
            <dt>{t.conflictNow}</dt><dd className="mono">{shown(f.id)}</dd>
            <dt>{t.conflictYours}</dt><dd className="mono">{values[f.id] ?? ''}</dd>
          </dl>
          <span className="acts">
            <button type="button" className="btn-2" onClick={() => { setValues({ ...values, [f.id]: shown(f.id) }); setBase({ ...base, [f.id]: shown(f.id) }); }}>{t.takeTheirs}</button>
            <button type="button" className="btn-2" onClick={() => { setBase({ ...base, [f.id]: shown(f.id) }); }}>{t.keepMine}</button>
          </span>
        </div>
      ))}
      <div className="cfg-acts">
        <span className="acts">
          <Button className="btn-2" disabled={hasInvalid || edit.busy || conflicts.length > 0} busy={edit.running === 'test'} onClick={() => { run('test'); }}>{direction === 'out' ? t.check : test === null ? t.test : t.reconnectSource}</Button>
          {edit.running === 'test' || edit.running === 'browse' ? <span className="help" role="status">{edit.progress === null || edit.progress === 0 ? t.connecting : t.listening(edit.progress)}</span> : null}
          {refused ? null : test === null ? <span className="help">{direction === 'in' ? t.testHelp : t.checkHelp}</span> : (
            <span className={test.ok ? 'state state-ok' : 'field-problem'} role="status">
              {test.ok ? (direction === 'in' ? t.testOk(en.at24(test.preview[0]?.at_ms ?? test.at_ms, now())) : t.checkOk(en.at24(test.at_ms, now()))) : t.testFailed(en.at24(test.at_ms, now()), test.cause ?? '')}
            </span>
          )}
        </span>
        <Button className="btn-2 btn-blued" disabled={!dirty || hasInvalid || edit.busy} busy={edit.running === 'settings'} onClick={save}>{t.save}</Button>
      </div>
      {refused ? <p className="field-problem" role="status"><Truncate text={t.testFailed(en.at24(test.at_ms, now()), test.cause ?? '')} /> {t.sourceUnchanged}</p> : null}
      {test === null || test.preview.length === 0 ? null : (
        <Table
          density="compact"
          caption={t.previewCaption(connection.id, test.preview.length)}
          rows={test.preview}
          rowKey={(r) => `${r.address}@${String(r.at_ms)}`}
          columns={[
            { key: 'address', header: t.previewColumns.address, cell: (r) => <span className="mono">{r.address}</span> },
            { key: 'value', header: t.previewColumns.value, align: 'end', cell: (r) => <span className="mono">{r.value}</span> },
            { key: 'at', header: t.previewColumns.at, cell: (r) => <span className="mono">{en.at24(r.at_ms, now())}</span> },
          ]}
        />
      )}
      {direction === 'in' && (finishDiscovery === undefined || test?.ok === true) ? <Points connection={connection} edit={edit} finishDiscovery={finishDiscovery} onBrowse={() => { run('browse'); }} /> : null}
    </section>
  );
}

/** One package-declared setting, drawn by its kind; nothing here knows a vendor or a field name. */
function Field({ id, field, value, onChange, onInvalid, connection }: { readonly id: string; readonly field: SetupField; readonly value: string; readonly onChange: (v: string) => void; readonly onInvalid: (invalid: boolean) => void; readonly connection?: string }) {
  const kind = field.kind;
  const help = kind.type === 'unsigned' || kind.type === 'decimal' ? [field.help, t.unit(kind.unit, kind.min, kind.max)].filter((s) => s !== '').join(' ') : field.help;
  if (kind.type === 'boolean' || kind.type === 'choice') {
    const options = kind.type === 'boolean' ? [{ value: 'true', label: t.yes }, { value: 'false', label: t.no }] : kind.options;
    return (
      <div className="field">
        <label htmlFor={id}><Truncate text={field.label} /></label>
        <Select id={id} value={value} onChange={(e) => { onChange(e.target.value); }}>
          {field.required ? null : <option value="">{en.absent}</option>}
          {options.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
        </Select>
        {help === '' ? null : <p className="help">{help}</p>}
      </div>
    );
  }
  if (isListField(field)) {
    return <ListField id={id} field={field} value={value} onChange={onChange} />;
  }
  if (kind.type === 'unsigned' && kind.unit === 'ms') {
    return <DurationField id={id} field={field} min={kind.min} max={kind.max} value={value} onChange={onChange} onInvalid={onInvalid} />;
  }
  return (
    <div className="field-with-help">
      <TextField id={id} label={<Truncate text={field.label} />} value={value} onChange={onChange} error={listProblem(field, value)} required={field.required} technical />
      {help === '' ? null : <p className="help">{help}</p>}
      {field.draft === null || connection === undefined ? null : <FieldAsk id={id} connection={connection} field={field} onDraft={onChange} />}
    </div>
  );
}

/** Ask for this field's value: the engine drafts it from what the source showed; it fills the field. */
function FieldAsk({ id, connection, field, onDraft }: { readonly id: string; readonly connection: string; readonly field: SetupField; readonly onDraft: (v: string) => void }) {
  const ask = useTextDraft({ start: (c, sentence) => c.askFieldStart(connection, field.id, sentence), draft: (c, job) => c.askFieldDraft(job) }, onDraft, { drafting: t.askFieldDrafting, drafted: t.askFieldDrafted });
  return <InlineAsk id={`${id}-ask`} label={t.askField(field.label)} placeholder={t.askFieldHelp} button={t.askFieldButton} ask={ask} />;
}

/** A secret field: typed once, kept by the engine's store, shown only as "stored, changed when by whom". */
function Secret({ connection, field, edit }: { readonly connection: DraftConnection; readonly field: SetupField; readonly edit: DraftEdit }) {
  const { now } = useEngine();
  const [typed, setTyped] = useState('');
  useMarkDraft(`secret:${field.id}`, typed !== '');
  const kept = connection.secrets[field.id] ?? null;
  const [changing, setChanging] = useState(kept === null);
  const id = `${connection.id}-${field.id}`;
  return (
    <div className="secret">
      {changing ? (
        <>
          <TextField id={id} label={<Truncate text={plainLabel(field.label)} />} type="password" autoComplete="new-password" value={typed} onChange={(v) => { edit.clear(); setTyped(v); }} />
          <div className="acts">
            <button type="button" className="btn-2" disabled={typed === '' || edit.busy} onClick={() => { edit.submit({ edit: 'secret', id: connection.id, field: field.id, value: typed }, () => { setTyped(''); setChanging(false); }); }}>{t.keepSecret}</button>
          </div>
        </>
      ) : (
        <p className="caption"><Truncate text={plainLabel(field.label)} /></p>
      )}
      <p className="help">{kept === null ? t.secretNone : t.secretKept(kept.by, en.at24(kept.at_ms, now()))}</p>
      {kept === null || changing ? null : (
        <div className="acts">
          <button type="button" className="linkish" onClick={() => { setChanging(true); }}>{t.changeSecret}</button>
          <button type="button" className="linkish" onClick={() => { edit.submit({ edit: 'secret', id: connection.id, field: field.id, value: null }, () => { setChanging(true); }); }}>{t.removeSecret}</button>
        </div>
      )}
    </div>
  );
}

/** A group's name and the facts every point in it shares (a table's rows, its change column). */
function GroupTitle({ name, rows }: { readonly name: string; readonly rows: readonly FoundPoint[] }) {
  const first = rows[0]?.details ?? {};
  const shared = Object.entries(first).filter(([label, value]) => label !== 'latest' && rows.every((p) => p.details[label] === value));
  return (
    <span className="group-title">
      <strong>{name}</strong>
      {shared.length === 0 ? null : <span className="help">{en.list(shared.map(([label, value]) => en.cell(label, value)))}</span>}
    </span>
  );
}

/** What a browse found, grouped as the source groups it; the chosen ones are read. */
export function matchesPoint(point: FoundPoint, search: string): boolean {
  const wanted = search.trim().toLocaleLowerCase();
  return [point.channel.address, point.name ?? '', point.group ?? '', ...point.path].some((part) =>
    part.toLocaleLowerCase().includes(wanted));
}

function Points({ connection, edit, onBrowse, finishDiscovery }: { readonly connection: DraftConnection; readonly edit: DraftEdit; readonly onBrowse: () => void; readonly finishDiscovery?: (() => void) | undefined }) {
  const { settings } = useEngine();
  const [search, setSearch] = useState('');
  const [page, setPage] = useState(0);
  const size = settings.page_items;
  const found = connection.found.filter((point) => matchesPoint(point, search));
  const pageIndex = Math.min(page, Math.max(0, Math.ceil(found.length / size) - 1));
  const offset = pageIndex * size;
  const visible = found.slice(offset, offset + size);
  const groupOf = (point: FoundPoint) => point.group ?? point.path[0] ?? '';
  const placeOf = (point: FoundPoint) => (point.path[0] === groupOf(point) ? point.path.slice(1) : point.path).join(' / ');
  const hasNames = connection.found.some((point) => point.name?.trim());
  const hasPlaces = connection.found.some((point) => placeOf(point).trim());
  const [chosen, setChosen] = useState<readonly string[]>(connection.points);
  useMarkDraft('connection-points', chosen.length !== connection.points.length || chosen.some((point) => !connection.points.includes(point)));
  const selected = new Set(chosen);
  const selectedGroups = new Set(connection.found.filter((point) => selected.has(point.channel.address)).map(groupOf));
  const same = chosen.length === connection.points.length && chosen.every((p) => connection.points.includes(p));
  const toggle = (address: string) => { setChosen(selected.has(address) ? chosen.filter((p) => p !== address) : [...chosen, address]); };
  return (
    <div className="points">
      <div className="acts">
        <Button className="btn-2" disabled={edit.busy} busy={edit.running === 'browse'} onClick={onBrowse}>{t.browse}</Button>
        <span className="help">{t.browseHelp}</span>
      </div>
      {connection.found.length === 0 ? <p className="help">{t.noneFound}</p> : (
        <>
          <TextField id="found-point-search" type="search" label={en.catalogue.searchPoints} value={search}
            onChange={(value) => { setSearch(value); setPage(0); }} />
          {visible.length === 0 ? <p className="help">{en.catalogue.noPointMatches}</p> : <Table
            density="compact"
            caption={t.pointsCaption(connection.id, connection.found.length, chosen.length)}
            rows={visible}
            rowKey={(p) => p.channel.address}
            group={{
              // The outermost folder (a database's table, a controller's area) groups the points;
              // what every point of it shares is said once, in its heading.
              of: groupOf,
              title: (key) => <GroupTitle name={key} rows={found.filter((point) => groupOf(point) === key)} />,
              actions: (key) => {
                const addresses = found.filter((point) => groupOf(point) === key).map((p) => p.channel.address);
                return (
                  <span className="acts">
                    <button type="button" className="btn-3" aria-label={t.chooseAll(key)} onClick={() => { setChosen([...new Set([...chosen, ...addresses])]); }}>{t.allLabel}</button>
                    <button type="button" className="btn-3" aria-label={t.chooseNone(key)} onClick={() => { setChosen(chosen.filter((a) => !addresses.includes(a))); }}>{t.noneLabel}</button>
                  </span>
                );
              },
            }}
            columns={[
              { key: 'use', header: t.pointColumns.use, cell: (p) => <input type="checkbox" aria-label={t.choosePoint(p.channel.address)} checked={selected.has(p.channel.address)} onChange={() => { toggle(p.channel.address); }} /> },
              ...(hasNames ? [{ key: 'name', header: t.pointColumns.name, cell: (p: FoundPoint) => <Truncate text={p.name ?? ''} /> }] : []),
              ...(hasPlaces ? [{ key: 'place', header: t.pointColumns.place, cell: (p: FoundPoint) => <Truncate text={placeOf(p)} /> }] : []),
              { key: 'latest', header: t.pointColumns.latest, align: 'end', cell: (p) => <span className="mono">{p.details.latest ?? ''}</span> },
              { key: 'address', header: t.pointColumns.address, cell: (p) => <Truncate text={p.channel.address} mono /> },
              { key: 'encoding', header: t.pointColumns.encoding, cell: (p) => <span className="mono">{p.details.data_type ?? p.channel.encoding}</span> },
            ]}
          />}
          <CursorControls label={en.catalogue.searchPoints}
            previous={pageIndex === 0 ? null : () => { setPage(pageIndex - 1); }}
            next={offset + size >= found.length ? null : () => { setPage(pageIndex + 1); }} />
          <div className="acts">
            {finishDiscovery === undefined ? null : <span>{t.sourceSelection(chosen.length, selectedGroups.size)}</span>}
            <button type="button" className="btn-2" disabled={edit.busy || (finishDiscovery === undefined ? same : chosen.length === 0)} onClick={() => { edit.submit({ edit: 'points', id: connection.id, points: chosen }, finishDiscovery ?? (() => undefined)); }}>{finishDiscovery === undefined ? t.usePoints : t.addToSite}</button>
          </div>
        </>
      )}
    </div>
  );
}
