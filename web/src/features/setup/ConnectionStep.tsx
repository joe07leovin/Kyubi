// Sources (step 3) and Outputs (step 5): connections on installed packages, each drawn from its
// package's declared fields. One component for both directions; only sources browse for points.
// Every change is one edit of the engine-held draft; a secret goes straight to the engine's
// secret store and is never shown again.
import { useState } from 'react';
import type { AdapterChoice, Direction, DraftConnection, SetupDraftView, SetupField } from '../../api/types';
import { useEngine, usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { ChoiceCards } from '../../components/ChoiceCards';
import { EmptyState } from '../../components/EmptyState';
import { StatusBadge } from '../../components/StatusBadge';
import { Table } from '../../components/Table';
import { TextField } from '../../components/TextField';
import { en } from '../../strings/en';
import { StepFoot } from './StepPage';
import { useDraftEdit, type DraftEdit } from './useDraftEdit';

const t = en.setup;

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
  const edit = useDraftEdit(view, reload);
  const connections = direction === 'in' ? view.draft.sources : view.draft.outputs;
  const [open, setOpen] = useState<string | null>(null);
  const shown = connections.find((c) => c.id === open) ?? connections.at(-1) ?? null;
  return (
    <Show state={choices}>
      {(offer) => {
        const packages = offer.adapters.filter((a) => a.direction === direction);
        return (
          <div className="step-form">
            {direction === 'in' ? (
              <div className="setup-facts">
                <h3 className="caption">{t.whereRuns}</h3>
                <p>{offer.collector === null ? en.absent : t.thisComputer(offer.collector)}</p>
                <p className="help">{t.otherComputer}</p>
                <h3 className="caption">{t.discovery}</h3>
                <p className="help">{t.discoveryMissing}</p>
              </div>
            ) : null}
            <AddConnection direction={direction} packages={packages} edit={edit} onAdded={setOpen} />
            <Table
              caption={direction === 'in' ? t.sourcesTable : t.outputsTable}
              rows={connections}
              rowKey={(c) => c.id}
              columns={[
                { key: 'name', header: t.columns.name, cell: (c) => <button type="button" className="linkish" aria-pressed={shown?.id === c.id} onClick={() => { setOpen(c.id); }}>{c.id}</button> },
                { key: 'package', header: direction === 'in' ? t.readWith : t.sendWith, cell: (c) => `${packages.find((p) => p.id === c.adapter)?.setup.label ?? c.adapter} ${c.version}` },
                ...(direction === 'in' ? [{ key: 'points', header: t.columns.points, align: 'end' as const, cell: (c: DraftConnection) => en.count(c.points.length) }] : []),
                { key: 'state', header: t.columns.state, cell: (c) => <TestState connection={c} direction={direction} /> },
              ]}
            />
            {connections.length === 0 ? <EmptyState text={t.noneYet(direction)} /> : null}
            {shown === null ? null : (
              <Connection key={shown.id} connection={shown} direction={direction} pack={packages.find((p) => p.id === shown.adapter && p.version === shown.version) ?? null} edit={edit} />
            )}
            {direction === 'out' && connections.length === 0 ? <p className="help">{t.sendsOnSign}</p> : null}
            <StepFoot back={back} label={label} disabled={!ready || edit.busy} problem={edit.problem} onGo={onDone} />
          </div>
        );
      }}
    </Show>
  );
}

function TestState({ connection, direction }: { readonly connection: DraftConnection; readonly direction: Direction }) {
  const test = connection.test;
  if (test === null) {
    return <StatusBadge tone="none" label={t.notTested} />;
  }
  return test.ok ? <StatusBadge tone="ok" label={direction === 'in' ? t.reading : t.checked} /> : <StatusBadge tone="fault" label={t.refusedTest} />;
}

function AddConnection({ direction, packages, edit, onAdded }: {
  readonly direction: Direction;
  readonly packages: readonly AdapterChoice[];
  readonly edit: DraftEdit;
  readonly onAdded: (id: string) => void;
}) {
  const [name, setName] = useState('');
  const [picked, setPicked] = useState<string | null>(packages.length === 1 ? (packages[0]?.id ?? null) : null);
  const pack = packages.find((p) => p.id === picked) ?? null;
  const id = name.trim();
  const add = () => {
    if (pack === null || id === '') {
      return;
    }
    edit.submit({ edit: 'add', direction, id, adapter: pack.id, version: pack.version }, () => { setName(''); onAdded(id); });
  };
  return (
    <section className="setup-add" aria-label={direction === 'in' ? t.newSource : t.newOutput}>
      <h3 className="caption">{direction === 'in' ? t.newSource : t.newOutput}</h3>
      {packages.length === 0 ? <EmptyState text={t.noPackages(direction)} /> : (
        <>
          <TextField id={`new-${direction}`} label={t.connectionName(direction)} placeholder={t.connectionExample(direction)} value={name} onChange={(v) => { edit.clear(); setName(v); }} />
          <p className="help">{t.nameRule}</p>
          <ChoiceCards
            label={direction === 'in' ? t.readWith : t.sendWith}
            name={`package-${direction}`}
            selected={picked}
            onSelect={setPicked}
            choices={packages.map((p) => ({ id: p.id, title: p.setup.label, flag: t.installed, detail: <><span>{p.setup.description}</span><span className="help">{t.version(p.version)}</span></> }))}
          />
          <div className="acts">
            <button type="button" className="btn-2" disabled={pack === null || id === '' || edit.busy} onClick={add}>{edit.running === 'add' ? t.adding : t.add}</button>
          </div>
        </>
      )}
      <p className="help">{t.library}</p>
    </section>
  );
}

function Connection({ connection, direction, pack, edit }: {
  readonly connection: DraftConnection;
  readonly direction: Direction;
  readonly pack: AdapterChoice | null;
  readonly edit: DraftEdit;
}) {
  const { now } = useEngine();
  const fields = pack?.setup.fields ?? [];
  const plain = fields.filter((f) => f.kind.type !== 'reference');
  // What a person must fill is shown; optional settings wait behind More settings.
  const asked = plain.filter((f) => f.required);
  const more = plain.filter((f) => !f.required);
  const secret = fields.filter((f) => f.kind.type === 'reference');
  const [values, setValues] = useState<Record<string, string>>(() => Object.fromEntries(plain.map((f) => [f.id, connection.values[f.id] ?? f.default ?? ''])));
  const changed = Object.fromEntries(Object.entries(values).filter(([k, v]) => (connection.values[k] ?? '') !== v));
  const dirty = Object.keys(changed).length > 0;
  const test = connection.test;
  const save = () => { edit.submit({ edit: 'settings', id: connection.id, values: changed }, () => undefined); };
  const run = (what: 'test' | 'browse') => {
    if (dirty) {
      edit.then({ edit: 'settings', id: connection.id, values: changed }, { edit: what, id: connection.id }, () => undefined);
    } else {
      edit.submit({ edit: what, id: connection.id }, () => undefined);
    }
  };
  return (
    <section className="connection" aria-label={t.settingsOf(connection.id)}>
      <div className="connection-head">
        <h3 className="h3">{t.settingsOf(connection.id)}</h3>
        <button type="button" className="linkish" onClick={() => { edit.submit({ edit: 'remove', id: connection.id }, () => undefined); }}>{t.remove(connection.id)}</button>
      </div>
      <p className="help">{pack === null ? t.noPackages(direction) : pack.setup.description}</p>
      <div className="field-grid">
        {asked.map((f) => <Field key={f.id} id={`${connection.id}-${f.id}`} field={f} value={values[f.id] ?? ''} onChange={(v) => { edit.clear(); setValues({ ...values, [f.id]: v }); }} />)}
      </div>
      {more.length === 0 ? null : (
        <details className="more-settings">
          <summary>{t.moreSettings(more.length)}</summary>
          <div className="field-grid">
            {more.map((f) => <Field key={f.id} id={`${connection.id}-${f.id}`} field={f} value={values[f.id] ?? ''} onChange={(v) => { edit.clear(); setValues({ ...values, [f.id]: v }); }} />)}
          </div>
        </details>
      )}
      {secret.map((f) => <Secret key={f.id} connection={connection} field={f} edit={edit} />)}
      <div className="acts">
        <button type="button" className="btn-2" disabled={!dirty || edit.busy} onClick={save}>{t.save}</button>
        <button type="button" className="btn-2" disabled={edit.busy} onClick={() => { run('test'); }}>{edit.running === 'test' ? (direction === 'in' ? t.testing : t.checking) : direction === 'in' ? t.test : t.check}</button>
        <span className="help">{direction === 'in' ? t.testHelp : t.checkHelp}</span>
      </div>
      {test === null ? null : (
        <p className={test.ok ? 'help' : 'field-problem'} role="status">
          {test.ok ? (direction === 'in' ? t.testOk(en.at24(test.at_ms, now())) : t.checkOk(en.at24(test.at_ms, now()))) : t.testFailed(en.at24(test.at_ms, now()), test.cause ?? '')}
        </p>
      )}
      {direction === 'in' ? <Points connection={connection} edit={edit} onBrowse={() => { run('browse'); }} /> : null}
    </section>
  );
}

/** One package-declared setting, drawn by its kind; nothing here knows a vendor or a field name. */
function Field({ id, field, value, onChange }: { readonly id: string; readonly field: SetupField; readonly value: string; readonly onChange: (v: string) => void }) {
  const kind = field.kind;
  const help = kind.type === 'unsigned' || kind.type === 'decimal' ? [field.help, t.unit(kind.unit, kind.min, kind.max)].filter((s) => s !== '').join(' ') : field.help;
  if (kind.type === 'boolean' || kind.type === 'choice') {
    const options = kind.type === 'boolean' ? [{ value: 'true', label: t.yes }, { value: 'false', label: t.no }] : kind.options;
    return (
      <div className="field">
        <label htmlFor={id}>{field.label}</label>
        <select id={id} className="select" value={value} onChange={(e) => { onChange(e.target.value); }}>
          {field.required ? null : <option value="">{en.absent}</option>}
          {options.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
        </select>
        {help === '' ? null : <p className="help">{help}</p>}
      </div>
    );
  }
  return (
    <div className="field-with-help">
      <TextField id={id} label={field.label} value={value} onChange={onChange} required={field.required} />
      {help === '' ? null : <p className="help">{help}</p>}
    </div>
  );
}

/** A secret field: typed once, kept by the engine's store, shown only as "stored, changed when by whom". */
function Secret({ connection, field, edit }: { readonly connection: DraftConnection; readonly field: SetupField; readonly edit: DraftEdit }) {
  const { now } = useEngine();
  const [typed, setTyped] = useState('');
  const kept = connection.secrets[field.id] ?? null;
  const [changing, setChanging] = useState(kept === null);
  const id = `${connection.id}-${field.id}`;
  return (
    <div className="secret">
      {changing ? (
        <>
          <TextField id={id} label={field.label} type="password" autoComplete="new-password" value={typed} onChange={(v) => { edit.clear(); setTyped(v); }} />
          <div className="acts">
            <button type="button" className="btn-2" disabled={typed === '' || edit.busy} onClick={() => { edit.submit({ edit: 'secret', id: connection.id, field: field.id, value: typed }, () => { setTyped(''); setChanging(false); }); }}>{t.keepSecret}</button>
          </div>
        </>
      ) : (
        <p><span className="caption">{field.label}</span> </p>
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

/** What a browse found, grouped as the source groups it; the chosen ones are read. */
function Points({ connection, edit, onBrowse }: { readonly connection: DraftConnection; readonly edit: DraftEdit; readonly onBrowse: () => void }) {
  const [chosen, setChosen] = useState<readonly string[]>(connection.points);
  const same = chosen.length === connection.points.length && chosen.every((p) => connection.points.includes(p));
  const toggle = (address: string) => { setChosen(chosen.includes(address) ? chosen.filter((p) => p !== address) : [...chosen, address]); };
  return (
    <div className="points">
      <div className="acts">
        <button type="button" className="btn-2" disabled={edit.busy} onClick={onBrowse}>{edit.running === 'browse' ? t.browsing : t.browse}</button>
        <span className="help">{t.browseHelp}</span>
      </div>
      {connection.found.length === 0 ? <p className="help">{t.noneFound}</p> : (
        <>
          <Table
            density="compact"
            caption={t.pointsCaption(connection.id, connection.found.length, chosen.length)}
            rows={connection.found}
            rowKey={(p) => p.channel.address}
            columns={[
              { key: 'use', header: t.pointColumns.use, cell: (p) => <input type="checkbox" aria-label={t.choosePoint(p.channel.address)} checked={chosen.includes(p.channel.address)} onChange={() => { toggle(p.channel.address); }} /> },
              { key: 'address', header: t.pointColumns.address, cell: (p) => <span className="mono">{p.channel.address}</span> },
              { key: 'name', header: t.pointColumns.name, cell: (p) => p.name ?? en.absent },
              { key: 'group', header: t.pointColumns.group, cell: (p) => p.group ?? en.absent },
              { key: 'encoding', header: t.pointColumns.encoding, cell: (p) => <span className="mono">{p.channel.encoding}</span> },
            ]}
          />
          <div className="acts">
            <button type="button" className="btn-2" disabled={same || edit.busy} onClick={() => { edit.submit({ edit: 'points', id: connection.id, points: chosen }, () => undefined); }}>{t.usePoints}</button>
          </div>
        </>
      )}
    </div>
  );
}
