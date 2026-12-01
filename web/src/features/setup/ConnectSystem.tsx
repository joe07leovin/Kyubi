// PROTOTYPE (main-work/setup-prototype): Connect a system, opened from Add in Sources or Outputs.
// Kind of system, how it speaks, its profile and its fields (Connect); the system's items and
// Kyubi's model linked both ways, or a database's tables (Map); a dry run (Try); then the
// set-up's own Check and sign. Every choice is in the address. Answered by the browser checks'
// fake only.
import { useState } from 'react';
import type { ConnectFit, ConnectLink, ConnectSystemView, Direction, SetupField } from '../../api/types';
import { useEngine, usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { useUrlState } from '../../app/url';
import { ChoiceCards } from '../../components/ChoiceCards';
import { DetailList } from '../../components/DetailList';
import { NumberedList } from '../../components/NumberedList';
import { Plate } from '../../components/Plate';
import { Stack } from '../../components/Stack';
import { StatusBadge, type Tone } from '../../components/StatusBadge';
import { Table } from '../../components/Table';
import { TextField } from '../../components/TextField';
import { en } from '../../strings/en';
import { Field, groups, splitSourceFields } from './ConnectionStep';
import { StepFoot } from './StepPage';
import { usePrototypeChange, type PrototypeChange } from './prototypeChange';

const t = en.setup.connect;
export const CONNECT_PHASES = ['kind', 'map', 'try'] as const;
export type ConnectPhase = (typeof CONNECT_PHASES)[number];
const VIEW = 'connect_system';
/** The address keys this page owns; leaving it clears them all. */
const KEYS = ['connect', 'category', 'transport', 'profile', 'tables'] as const;

export function phaseOf(value: string): ConnectPhase | null {
  return CONNECT_PHASES.find((p) => p === value) ?? null;
}

/** Leaves Connect a system: every key it put in the address goes. */
function leave() {
  const [path, query] = window.location.hash.split('?');
  const params = new URLSearchParams(query);
  for (const key of KEYS) { params.delete(key); }
  const rest = params.toString();
  window.location.hash = `${path ?? '#/'}${rest === '' ? '' : `?${rest}`}`;
}

const orNull = (value: string) => (value === '' ? null : value);

export function ConnectSystem({ direction, onSigned }: { readonly direction: Direction; readonly onSigned: () => void }) {
  const [phaseText, setPhase] = useUrlState('connect');
  const [category, setCategory] = useUrlState('category');
  const [transport, setTransport] = useUrlState('transport');
  const [profile, setProfile] = useUrlState('profile');
  const query = { direction, category: orNull(category), transport: orNull(transport), profile: orNull(profile) };
  const [polled] = usePoll((client, signal) => client.connectSystem(query, signal), `${VIEW}:${direction}:${category}:${transport}:${profile}`);
  const change = usePrototypeChange(VIEW);
  const phase = phaseOf(phaseText) ?? 'kind';
  return (
    <Show state={polled}>
      {(view) => {
        switch (phase) {
          case 'kind':
            return <Kind view={view} change={change} picked={{ category, transport, profile }} pick={{ category: setCategory, transport: (v) => { setTransport(v); setProfile(''); }, profile: setProfile }}
              back={leave} next={() => { setPhase('map'); }} />;
          case 'map':
            return <MapPhase view={view} change={change} back={() => { setPhase('kind'); }} next={() => { setPhase('try'); }} />;
          case 'try':
            return <TryPhase view={view} change={change} back={() => { setPhase('map'); }} next={() => { change.send((c) => c.connectChange({ change: 'add_to_draft', name: category }), () => { leave(); onSigned(); }); }} />;
        }
      }}
    </Show>
  );
}

function Kind({ view, change, picked, pick, back, next }: {
  readonly view: ConnectSystemView;
  readonly change: PrototypeChange;
  readonly picked: { readonly category: string; readonly transport: string; readonly profile: string };
  readonly pick: { readonly category: (v: string) => void; readonly transport: (v: string) => void; readonly profile: (v: string) => void };
  readonly back: () => void;
  readonly next: () => void;
}) {
  const { now } = useEngine();
  const ready = picked.category !== '' && picked.transport !== '';
  return (
    <div className="step-form">
      <ChoiceCards label={t.category} name="connect-category" selected={picked.category === '' ? null : picked.category} onSelect={pick.category}
        choices={view.categories.map((c) => ({ id: c.id, title: c.label, detail: null }))} />
      <p className="help">{t.categoryHelp}</p>
      <ChoiceCards label={t.transport} name="connect-transport" selected={picked.transport === '' ? null : picked.transport} onSelect={pick.transport}
        choices={view.transports.map((c) => ({ id: c.id, title: c.label, detail: c.line }))} />
      {view.profiles.length === 0 ? null : <>
        <ChoiceCards label={t.profile} name="connect-profile" selected={picked.profile === '' ? null : picked.profile} onSelect={pick.profile}
          choices={view.profiles.map((c) => ({ id: c.id, title: c.label, detail: c.line }))} />
        <p className="help">{t.profileHelp}</p>
      </>}
      {ready ? <Settings key={picked.transport} fields={view.fields} change={change} /> : <p className="help">{t.pickFirst}</p>}
      {view.reached === null ? null : (
        <Plate title={t.reached(en.at24(view.reached.at_ms, now()), view.reached.answered_ms)}>
          <DetailList rows={[{ label: t.found, value: view.reached.found }, { label: t.can, value: view.reached.can }]} />
          {view.reached.warning === null ? null : <p><StatusBadge tone="warn" label={t.checkThis} /> {view.reached.warning}</p>}
        </Plate>
      )}
      <StepFoot back={back} label={t.nextMap} disabled={view.reached === null} busy={change.busy} problem={change.problem} onGo={next} />
    </div>
  );
}

/** The transport's own fields, drawn exactly as a package's: essentials, then Advanced. */
function Settings({ fields, change }: { readonly fields: readonly SetupField[]; readonly change: PrototypeChange }) {
  const [values, setValues] = useState<Record<string, string>>(() => Object.fromEntries(fields.map((f) => [f.id, f.default ?? ''])));
  const { essentials, advanced } = splitSourceFields(fields);
  const draw = (section: readonly SetupField[]) => groups(section).map((g) => (
    <fieldset key={g.title} className="field-group">
      <legend className="caption">{g.title}</legend>
      <div className="field-grid">
        {g.fields.map((f) => (f.kind.type === 'reference'
          ? <TextField key={f.id} id={`connect-${f.id}`} label={f.label} type="password" autoComplete="new-password" value={values[f.id] ?? ''} onChange={(v) => { setValues({ ...values, [f.id]: v }); }} />
          : <Field key={f.id} id={`connect-${f.id}`} field={f} value={values[f.id] ?? ''} onInvalid={() => undefined} onChange={(v) => { setValues({ ...values, [f.id]: v }); }} />))}
      </div>
    </fieldset>
  ));
  return (
    <Plate title={t.whereHow}>
      {draw(essentials)}
      {advanced.length === 0 ? null : <details className="more-settings"><summary>{en.setup.sourceAdvanced(advanced.length)}</summary>{draw(advanced)}</details>}
      <div><button type="button" className="btn-2" disabled={change.busy} onClick={() => { change.send((c) => c.connectChange({ change: 'connect', values })); }}>{t.connectButton}</button></div>
    </Plate>
  );
}

const toneOf = (state: ConnectLink['state']): Tone => (state === 'unresolved' ? 'warn' : 'none');

/** A row's decision: confirm or reject an open proposal, undo a confirmed one, pick for an unresolved one. */
function Decide({ id, what, state, change, pick }: { readonly id: string; readonly what: string; readonly state: ConnectLink['state']; readonly change: PrototypeChange; readonly pick: string }) {
  const send = (accept: boolean) => { change.send((c) => c.connectChange({ change: 'link', id, accept })); };
  switch (state) {
    case 'confirmed':
      return <button type="button" className="linkish" aria-label={t.undoOf(what)} disabled={change.busy} onClick={() => { send(false); }}>{t.undo}</button>;
    case 'open':
      return <span className="acts"><button type="button" className="btn-2" aria-label={t.confirmOf(what)} disabled={change.busy} onClick={() => { send(true); }}>{t.confirm}</button><button type="button" className="linkish" aria-label={t.rejectOf(what)} disabled={change.busy} onClick={() => { send(false); }}>{t.reject}</button></span>;
    case 'unresolved':
      return <span className="acts"><a className="btn-2" href="#/decisions" aria-label={t.pickOf(what)}>{pick}</a><button type="button" className="linkish" aria-label={t.rejectOf(what)} disabled={change.busy} onClick={() => { send(false); }}>{t.leaveOut}</button></span>;
  }
}

function MapPhase({ view, change, back, next }: { readonly view: ConnectSystemView; readonly change: PrototypeChange; readonly back: () => void; readonly next: () => void }) {
  const [tables, setTables] = useUrlState('tables');
  if (view.stores && view.tables !== null) {
    const refused = view.tables.existing.filter((f) => !f.fits).length;
    return (
      <div className="step-form">
        <ChoiceCards label={t.tablesQuestion} name="connect-tables" selected={tables === '' ? null : tables} onSelect={setTables}
          choices={[{ id: 'existing', title: t.useExisting, detail: t.existingDetail }, { id: 'create', title: t.letCreate, detail: t.createDetail }]} />
        {tables === 'create' ? <Create view={view} /> : null}
        {tables === 'existing' ? <Existing fits={view.tables.existing} change={change} /> : null}
        <StepFoot back={back} label={t.nextTry} disabled={tables === '' || (tables === 'existing' && refused > 0)} busy={change.busy} problem={change.problem} onGo={next} />
      </div>
    );
  }
  const linked = view.links.filter((l) => l.state === 'confirmed').length;
  const open = view.links.filter((l) => l.state === 'open').length;
  const unresolved = view.links.filter((l) => l.state === 'unresolved').length;
  return (
    <div className="step-form">
      <p className="help">{t.mapLead}</p>
      <Plate title={t.phases.map} action={<span className="help">{t.counts(linked, open, unresolved)}</span>}>
        <Table<ConnectLink>
          caption={t.phases.map}
          density="compact"
          rows={view.links}
          rowKey={(l) => l.id}
          rowTone={(l) => toneOf(l.state)}
          group={{ of: (l) => l.group, title: (group, rows) => t.groupLine(group, rows.length) }}
          columns={[
            { key: 'kyubi', header: t.linkColumns.kyubi, cell: (l) => (l.kyubi === null ? <span className="help">{t.notInModel}</span> : <Stack gap="tight"><span className="mono">{l.kyubi}</span><span className="help">{l.kyubi_kind}</span></Stack>) },
            { key: 'way', header: t.linkColumns.way, cell: (l) => t.ways[l.direction] },
            { key: 'system', header: t.linkColumns.system, cell: (l) => <Stack gap="tight"><span>{l.system ?? t.noItem}</span>{l.system_id === null ? null : <span className="help mono">{l.system_id}</span>}</Stack> },
            { key: 'sure', header: t.linkColumns.sure, align: 'end', cell: (l) => (l.percent === null ? null : <span className="figure">{t.percent(l.percent)}</span>) },
            { key: 'from', header: t.linkColumns.from, cell: (l) => <Stack gap="tight"><span>{l.evidence}</span>{l.by === null ? null : <span className="help">{t.confirmedBy(l.by)}</span>}</Stack> },
            { key: 'act', header: '', align: 'end', cell: (l) => <Decide id={l.id} what={l.kyubi ?? l.system ?? l.id} state={l.state} change={change} pick={l.kyubi === null ? t.addToModel : t.pick} /> },
          ]}
        />
      </Plate>
      <p className="help">{t.unplaced} <a href="#/site?tab=tags">{t.unplacedLink}</a></p>
      <StepFoot back={back} label={t.nextTry} disabled={false} busy={change.busy} problem={change.problem} onGo={next} />
    </div>
  );
}

/** Let Kyubi create them: the tables its format profile makes, read only. */
function Create({ view }: { readonly view: ConnectSystemView }) {
  if (view.tables === null) { return null; }
  const count = new Set(view.tables.create.map((c) => c.table)).size;
  return (
    <Plate title={t.letCreate}>
      <p className="help">{t.createLine(count, view.tables.schema)}</p>
      <DetailList rows={[{ label: t.format, value: view.tables.format }]} />
      <Table
        caption={t.letCreate}
        density="compact"
        rows={view.tables.create}
        rowKey={(c) => `${c.table}.${c.column}`}
        group={{ of: (c) => c.table, title: (table) => <span className="mono">{table}</span> }}
        columns={[
          { key: 'column', header: t.createColumns.column, cell: (c) => <span className="mono">{c.column}</span> },
          { key: 'type', header: t.createColumns.type, cell: (c) => <span className="mono">{c.type}</span> },
          { key: 'holds', header: t.createColumns.holds, cell: (c) => c.holds },
        ]}
      />
    </Plate>
  );
}

/** Use existing tables: Kyubi's fields into the person's columns, each with its type check. */
function Existing({ fits, change }: { readonly fits: readonly ConnectFit[]; readonly change: PrototypeChange }) {
  const refused = fits.filter((f) => !f.fits).length;
  const found = new Map(fits.map((f) => [f.table, f.table_found]));
  return (
    <Plate title={t.useExisting} action={<span className="help">{t.fitCounts(fits.length - refused, refused)}</span>}>
      <Table<ConnectFit>
        caption={t.useExisting}
        density="compact"
        rows={fits}
        rowKey={(f) => f.id}
        rowTone={(f) => (f.fits ? 'none' : 'fault')}
        group={{ of: (f) => f.table, title: (table) => <span className="mono">{t.tableLine(table, found.get(table) ?? false)}</span> }}
        columns={[
          { key: 'field', header: t.fitColumns.field, cell: (f) => <Stack gap="tight"><span className="mono">{f.field}</span><span className="help">{f.field_type}</span></Stack> },
          { key: 'column', header: t.fitColumns.column, cell: (f) => <Stack gap="tight"><span className="mono">{f.column ?? t.pickColumn}</span>{f.column_type === null ? null : <span className="help mono">{f.column_type}</span>}</Stack> },
          { key: 'check', header: t.fitColumns.check, cell: (f) => <Stack gap="tight"><StatusBadge tone={f.fits ? 'ok' : 'fault'} label={f.fits ? t.fits : t.refused} />{f.why === null ? null : <span className="help">{f.why}</span>}{f.example === null ? null : <span className="help mono">{f.example}</span>}</Stack> },
          { key: 'sure', header: t.fitColumns.sure, align: 'end', cell: (f) => (f.percent === null ? null : <span className="figure">{t.percent(f.percent)}</span>) },
          { key: 'act', header: '', align: 'end', cell: (f) => <Decide id={f.id} what={f.field} state={f.fits ? f.state : 'unresolved'} change={change} pick={t.pickColumn} /> },
        ]}
      />
      <p className="help">{t.refusedBlocks}</p>
    </Plate>
  );
}

/** A dry run: what Kyubi would send or keep, field by field, and where each value comes from. */
function TryPhase({ view, change, back, next }: { readonly view: ConnectSystemView; readonly change: PrototypeChange; readonly back: () => void; readonly next: () => void }) {
  const run = view.dry_run;
  return (
    <div className="step-form">
      <p className="help">{t.tryLead}</p>
      {run === null ? null : <>
        <Plate title={run.title}>
          <p className="help">{run.line}</p>
          <Table
            caption={run.title}
            density="compact"
            rows={run.rows}
            rowKey={(r) => r.field}
            rowTone={(r) => (r.open ? 'warn' : 'none')}
            columns={[
              { key: 'name', header: t.tryColumns.name, cell: (r) => r.name },
              { key: 'field', header: t.tryColumns.field, cell: (r) => <span className="mono">{r.field}</span> },
              { key: 'value', header: t.tryColumns.value, cell: (r) => (r.value === null ? <span className="help">{t.notSent}</span> : <span className="mono">{r.value}</span>) },
              { key: 'from', header: t.tryColumns.from, cell: (r) => (r.open ? <Stack gap="tight"><span>{r.from}</span><a className="linkish" href="#/decisions">{t.mapIt}</a></Stack> : r.from) },
            ]}
          />
        </Plate>
        <Plate title={t.whenReal}>
          <NumberedList items={run.steps} />
        </Plate>
      </>}
      <StepFoot back={back} label={t.nextSign} disabled={false} busy={change.busy} problem={change.problem} onGo={next} />
    </div>
  );
}
