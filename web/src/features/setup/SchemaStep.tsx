import { useDeferredValue, useState } from 'react';
import type { MachineTypeDraft, SchemaChoice, SetupDraftView, SetupEdit } from '../../api/types';
import { useEngine, usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { Catalogue } from '../../components/Catalogue';
import { Icon } from '../../components/Icon';
import { EmptyState } from '../../components/EmptyState';
import { Plate } from '../../components/Plate';
import { ViewTabs } from '../../components/ViewTabs';
import { en } from '../../strings/en';
import { StepFoot } from './StepPage';
import { useDraftEdit } from './useDraftEdit';

const t = en.setup;

/** A level as edited here: its name now and the pack's name it came from (null when added). */
interface Level { readonly key: string; readonly name: string; readonly was: string | null }

const levelsOf = (pack: SchemaChoice | null): Level[] => (pack?.levels ?? []).map((name, at) => ({ key: `pack-${String(at)}`, name, was: name }));
const same = (a: readonly string[], b: readonly string[]) => a.length === b.length && a.every((x, i) => x === b[i]);

/**
 * Schema (step 2): how Kyubi exposes this site (v27 setup.html?step=2). The packs as tiles; the
 * chosen one's levels in order, renamed in place, removed or added; how a value is named; the
 * machine types with what each measures, as an editable table. Picking a pack starts its levels
 * afresh; Reset goes back to the pack as it is.
 */
export function SchemaStep({ view, reload, back, onDone, label }: {
  readonly view: SetupDraftView;
  readonly reload: () => void;
  readonly back: () => void;
  readonly onDone: () => void;
  readonly label: string;
}) {
  const { settings } = useEngine();
  const [choices, refreshChoices] = usePoll((client, signal) => client.setupChoices(signal), 'setup_choices');
  const [picked, setPicked] = useState<string | null>(null);
  const [levels, setLevels] = useState<Level[] | null>(null);
  const [edited, setTypes] = useState<readonly MachineTypeDraft[] | null>(null);
  // Two tabs (owner 2026-11-22): set up the schema, then preview it full width. The choices are
  // held here, so switching tabs keeps them.
  const [tab, setTab] = useState<'setup' | 'preview'>('setup');
  const edit = useDraftEdit(view, reload);
  const offer = choices.kind === 'ready' ? choices.data : null;
  // Nothing chosen yet: the pack its own card recommends is chosen to start with (owner 2026-11-22).
  const selected = picked ?? view.draft.schema ?? offer?.schemas.find((s) => s.recommended)?.id ?? null;
  const template = offer?.templates.find((x) => x.id === view.draft.template) ?? null;
  const pack = offer?.schemas.find((s) => s.id === selected) ?? null;
  const shown = levels ?? levelsOf(pack);
  // The pack's own machine types until the person changes them.
  const types = edited ?? (pack?.machine_types ?? []).map((name) => ({ name, measures: [...(pack?.measures[name] ?? [])] }));
  const shaped = !same(shown.map((l) => l.name), pack?.levels ?? []) || edited !== null;
  const reset = () => { edit.clear(); setLevels(null); setTypes(null); };
  const save = (event: { preventDefault: () => void }) => {
    event.preventDefault();
    if (selected === null) {
      return;
    }
    const shape: SetupEdit = { edit: 'schema_shape', levels: shown.map((l) => l.name), machine_types: types };
    const choose: SetupEdit = { edit: 'schema', pack: selected };
    const changedPack = selected !== view.draft.schema;
    if (!changedPack && !shaped) {
      onDone();
      return;
    }
    const finish = () => { setPicked(null); onDone(); };
    if (changedPack && shaped) {
      edit.then(choose, shape, finish);
    } else {
      edit.submit(changedPack ? choose : shape, finish);
    }
  };
  // The engine takes no level or type changes yet: its refusal is said as such, not as a bad value.
  // No pack at all: the step cannot be passed, and says why (a site needs a schema).
  const noPack = offer !== null && offer.schemas.length === 0;
  const problem = noPack ? t.noSchemasBlocked : shaped && edit.problem === t.badValue ? t.shapeRefused : edit.problem;
  const blank = shown.some((l) => l.name.trim() === '') || types.some((m) => m.name.trim() === '');
  // The engine's preview of the chosen pack (its real encoder): levels sent only when customised.
  // Typing is deferred, each pack and level list is its own query (a stale answer is never
  // shown), and a query no longer shown is aborted.
  const asked = useDeferredValue(same(shown.map((l) => l.name), pack?.levels ?? []) || shown.some((l) => l.name.trim() === '') ? null : shown.map((l) => l.name));
  const [preview] = usePoll(
    (client, signal) => client.schemaPreview(selected ?? '', asked, view.draft.site_name, signal),
    `schema_preview:${selected ?? ''}:${asked === null ? '' : JSON.stringify(asked)}:${view.draft.site_name ?? ''}`,
    selected !== null,
  );
  return (
    <form className="step-form" onSubmit={save} aria-label={t.step.schema}>
      <Show state={choices}>
        {(data) => data.schemas.length === 0 ? <EmptyState text={t.noSchemas} /> : <>
          <ViewTabs label={t.schemaTabs.label} tabs={[{ id: 'setup', label: t.schemaTabs.setup }, { id: 'preview', label: t.schemaTabs.preview }]} selected={tab} onSelect={setTab} />
          {tab === 'preview' ? (pack === null ? <p className="help">{t.schemaTabs.pickFirst}</p> : (
            <div className="plates schema-preview">
              <Plate title={t.structure}>
                <Show state={preview}>
                  {(shownPreview) => <SchemaTree levels={shownPreview.tree.levels} types={edited === null ? shownPreview.tree.machine_types : types.map((m) => m.name)} />}
                </Show>
              </Plate>
              <Plate title={t.publishedAs}>
                <Show state={preview}>
                  {(shownPreview) => <Published topic={shownPreview.sample.topic} payload={shownPreview.sample.payload} lead={shownPreview.sample.lead} />}
                </Show>
              </Plate>
            </div>
          )) : (
          /* Packs as a grid of cards, the same grid as the adapters' (owner 2026-11-23): icon, name,
             one line and its tag, all from the pack's own data; search and category chips above. */
          <><Plate title={t.schemaTiles}><Catalogue
            grid
            id="schemas"
            label={t.schemaTiles}
            size={settings.page_items}
            selected={selected}
            onPick={(id) => { reset(); setPicked(id); }}
            items={data.schemas.map((s) => ({
              id: s.id, title: s.title, line: s.line, icon: s.icon,
              // The pack's own category (card data); a pack that files itself nowhere is the company's own.
              category: s.category === '' ? t.company : s.category,
              badge: s.in_use ? t.inUse : s.recommended ? t.recommended : '',
              // No schema evidence is gathered yet: the pack's recommended flag suggests it.
              suggested: s.recommended ? 0 : null,
            }))}
            last={<UploadSchema busy={edit.busy} upload={(text, id) => { reset(); edit.submit({ edit: 'schema_upload', text }, () => { refreshChoices(); setPicked(id); }); }} />}
          /></Plate>
            {pack === null ? null : <>
              {template === null || template.machine_kinds.length === 0 ? null : (
                <Plate title={t.fromTemplate(template.label)}>
                  <ul className="plain template-kinds">{template.machine_kinds.map((k) => <li key={k.name}><strong>{k.name}</strong> <span className="help">{k.measures.join(', ')}</span></li>)}</ul>
                  {template.samples.length === 0 ? null : <><h4 className="caption">{t.samplesTitle}</h4>{template.samples.map((sample) => <p key={sample} className="mono path">{sample}</p>)}</>}
                </Plate>
              )}
              {/* The chosen pack's levels as chips in order and its machine types with what each
                  measures: shown, changed in place (v27), never hidden behind a disclosure. */}
              <Plate title={t.levelsInOrder} action={shaped ? <button type="button" className="linkish" onClick={reset}>{t.reset}</button> : undefined}>
                <Levels levels={shown} onChange={(next) => { edit.clear(); setLevels(next); }} />
                {/* One form everywhere: the line reads as the published topic (the engine's preview). */}
                <p className="help">{t.valueNamed} <span className="mono path">{preview.kind === 'ready' ? preview.data.sample.topic : pack.example}</span></p>
              </Plate>
              {/* Collapsed to start with (owner 2026-11-23): one line says what it holds. */}
              <details className="plate machine-types">
                <summary><span className="plate-title">{t.machineTypesCount(types.length)}</span><span className="help">{t.machineTypesWhy}</span></summary>
                <Types types={types} onChange={(next) => { edit.clear(); setTypes(next); }} />
              </details>
            </>}
          </>
          )}
        </>}
      </Show>
      <StepFoot back={back} label={edit.busy ? t.saving : label} disabled={noPack || selected === null || blank || edit.busy} problem={problem} />
    </form>
  );
}

/** The levels in order: rename one in place, remove one, add one at the end. */
function Levels({ levels, onChange }: { readonly levels: readonly Level[]; readonly onChange: (next: Level[]) => void }) {
  const [editing, setEditing] = useState<string | null>(null);
  const [added, setAdded] = useState(0);
  const put = (key: string, name: string) => { onChange(levels.map((l) => (l.key === key ? { ...l, name } : l))); };
  return (
    <ol className="levels" aria-label={t.levelsInOrder}>
      {levels.map((level) => (
        <li key={level.key}>
          {editing === level.key ? (
            <span className="chip chip-edit">
              <label className="sr-only" htmlFor={`level-${level.key}`}>{t.levelName}</label>
              <input
                id={`level-${level.key}`}
                className="chip-input"
                value={level.name}
                // The person asked to rename this level: the field is where the typing goes.
                // eslint-disable-next-line jsx-a11y/no-autofocus
                autoFocus
                onChange={(e) => { put(level.key, e.target.value); }}
                onBlur={() => { setEditing(null); }}
                onKeyDown={(e) => { if (e.key === 'Enter' || e.key === 'Escape') { e.preventDefault(); setEditing(null); } }}
              />
              {level.was !== null && level.was !== level.name ? <small>{t.was(level.was)}</small> : null}
            </span>
          ) : (
            <span className="chip">
              <button type="button" className="chip-name" aria-label={t.renameLevel(level.name)} onClick={() => { setEditing(level.key); }}>{level.name}</button>
              {level.was !== null && level.was !== level.name ? <small>{t.was(level.was)}</small> : null}
              <button type="button" className="chip-x" aria-label={t.removeLevel(level.name)} onClick={() => { onChange(levels.filter((l) => l.key !== level.key)); }}>{t.removeMark}</button>
            </span>
          )}
        </li>
      ))}
      <li className="levels-add">
        <button type="button" className="chip chip-add" onClick={() => { const key = `new-${String(added)}`; setAdded(added + 1); onChange([...levels, { key, name: t.newLevel, was: null }]); setEditing(key); }}>{t.addLevel}</button>
      </li>
    </ol>
  );
}

/** Machine types and what each measures: one row each, changed in place, one more at the foot. */
function Types({ types, onChange }: { readonly types: readonly MachineTypeDraft[]; readonly onChange: (next: MachineTypeDraft[]) => void }) {
  const [editing, setEditing] = useState<number | null>(null);
  // What the person types in the measures field, kept as typed (commas, spaces) and split on Done.
  const [measures, setMeasures] = useState('');
  // A stable id per row: a removed row never hands its id (and its field state) to the next one.
  const [ids, setIds] = useState<readonly number[]>(() => types.map((_, at) => at));
  // Rows the draft gained elsewhere get ids no kept row holds (below zero).
  const rowIds = types.map((_, at) => ids[at] ?? -1 - at);
  const fresh = () => Math.max(0, ...rowIds) + 1;
  const put = (at: number, next: MachineTypeDraft) => { onChange(types.map((m, i) => (i === at ? next : m))); };
  const split = (text: string) => text.split(',').map((x) => x.trim()).filter((x) => x !== '');
  const edit = (at: number) => { setMeasures((types[at]?.measures ?? []).join(', ')); setEditing(at); };
  const done = (at: number, type: MachineTypeDraft) => { put(at, { ...type, measures: split(measures) }); setEditing(null); };
  const remove = (at: number) => { setEditing(null); setIds(rowIds.filter((_, i) => i !== at)); onChange(types.filter((_, i) => i !== at)); };
  const add = () => { setIds([...rowIds, fresh()]); onChange([...types, { name: '', measures: [] }]); setMeasures(''); setEditing(types.length); };
  const rows = types.map((type, at) => ({ type, at, id: rowIds[at] ?? at }));
  return (
    <table className="types"><caption className="sr-only">{t.machineTypes}</caption>
      <thead><tr><th>{t.typeColumns.type}</th><th>{t.typeColumns.measures}</th><th className="end"><span className="sr-only">{t.typeColumns.change}</span></th></tr></thead>
      <tbody>
        {rows.length === 0 ? <tr><td colSpan={3} className="help">{t.noTypes}</td></tr> : null}
        {rows.map(({ type, at, id }) => editing === at ? (
          <tr key={`type-${String(id)}`} className="types-edit">
            <td><label className="sr-only" htmlFor={`type-name-${String(id)}`}>{t.typeName}</label><input id={`type-name-${String(id)}`} className="input" value={type.name} onChange={(e) => { put(at, { ...type, name: e.target.value }); }} /></td>
            <td><label className="sr-only" htmlFor={`type-measures-${String(id)}`}>{t.typeMeasures}</label><input id={`type-measures-${String(id)}`} className="input" value={measures} onChange={(e) => { setMeasures(e.target.value); }} /></td>
            <td className="end"><span className="acts"><button type="button" className="linkish" onClick={() => { done(at, type); }}>{t.typeDone}</button><button type="button" className="linkish" aria-label={t.removeType(type.name)} onClick={() => { remove(at); }}>{t.removeLabel}</button></span></td>
          </tr>
        ) : (
          <tr key={`type-${String(id)}`}>
            <td>{type.name}</td>
            <td className="help">{type.measures.join(' · ')}</td>
            <td className="end"><button type="button" className="linkish" aria-label={t.editType(type.name)} onClick={() => { edit(at); }}>{t.edit}</button></td>
          </tr>
        ))}
        <tr className="types-add"><td colSpan={3}><button type="button" className="linkish" onClick={add}>{t.addType}</button></td></tr>
      </tbody>
    </table>
  );
}

/** One sample signal as the engine publishes it under the chosen schema: its topic (below the
 * output's own root) and its message, read only. */
function Published({ topic, payload, lead }: { readonly topic: string; readonly payload: string; readonly lead: readonly string[] }) {
  const { first, rest } = split(payload, lead);
  return <div className="published">
    <p className="mono path topic">{topic}</p>
    <pre className="mono payload" aria-label={t.payload}>{first}</pre>
    {rest === null ? null : <details className="more-fields"><summary>{t.moreFields}</summary><pre className="mono payload">{rest}</pre></details>}
  </div>;
}

/** The message as sent, its `lead` keys first (in that order) and the others apart; display only:
 * the payload itself is never changed. Not JSON: shown as sent. */
function split(payload: string, lead: readonly string[]): { readonly first: string; readonly rest: string | null } {
  let parsed: unknown;
  try { parsed = JSON.parse(payload); } catch { return { first: payload, rest: null }; }
  if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed) || lead.length === 0) {
    return { first: JSON.stringify(parsed, null, '  '), rest: null };
  }
  const entries = Object.entries(parsed);
  const shownFirst = lead.flatMap((key) => entries.filter(([k]) => k === key));
  const others = entries.filter(([k]) => !lead.includes(k));
  return {
    first: JSON.stringify(Object.fromEntries(shownFirst), null, '  '),
    rest: others.length === 0 ? null : JSON.stringify(Object.fromEntries(others), null, '  '),
  };
}

/** The deepest level the tree draws apart; deeper ones line up with it (no runaway indent). */
/** The last card of the schema grid: a person's own pack file, checked by the engine as a shipped
 * pack is (its reason in plain words when it cannot be used), then uploaded and chosen. */
function UploadSchema({ busy, upload }: { readonly busy: boolean; readonly upload: (text: string, id: string) => void }) {
  const { client } = useEngine();
  const [checking, setChecking] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const picked = (file: File | undefined) => {
    if (file === undefined) { return; }
    setProblem(null);
    setChecking(true);
    void file.text()
      .then((text) => client.schemaCheck(text).then((checked) => {
        if (checked.id === null) { setProblem(checked.problem ?? t.uploadUnreadable); return; }
        upload(text, checked.id);
      }))
      .catch(() => { setProblem(t.uploadUnreadable); })
      .finally(() => { setChecking(false); });
  };
  return (
    <div className="pkg pkg-upload">
      <span className="pkg-icon"><Icon name="upload" /></span>
      <span className="pkg-top"><span className="pkg-title">{t.uploadSchema}</span></span>
      <span className="pkg-text">{checking ? t.uploadChecking : t.uploadSchemaLine}</span>
      <input id="schema-upload" className="sr-only" type="file" accept=".toml,text/plain" aria-label={t.uploadSchema} disabled={busy || checking} onChange={(event) => { picked(event.target.files?.[0]); event.target.value = ''; }} />
      <label className="btn-2 pkg-pick" htmlFor="schema-upload">{t.chooseFile}</label>
      {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
    </div>
  );
}

const DEEPEST = 8;

/** The chosen schema as a compact tree, read only: one column, each level one step in with a
 * connector. The machine types sit on one muted line beside the machine level (the last level but
 * one), so the signal follows it directly. Labels are the pack's own. */
function SchemaTree({ levels, types }: { readonly levels: readonly string[]; readonly types: readonly string[] }) {
  if (levels.length === 0) { return <p className="help">{t.flat}</p>; }
  // The machine level is the one above the signal, the last level.
  const machineAt = levels.findLastIndex((_, at) => at < levels.length - 1);
  return <ol className="schema-tree" aria-label={t.structure}>
    {levels.map((name, at) => (
      <li key={`level-${String(at)}`} data-depth={Math.min(at, DEEPEST)}>
        <span>{name}</span>
        {at === machineAt && types.length > 0 ? <span className="schema-types">{t.typesBeside(types)}</span> : null}
      </li>
    ))}
  </ol>;
}
