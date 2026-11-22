import { useState } from 'react';
import type { MachineTypeDraft, SchemaChoice, SetupDraftView, SetupEdit } from '../../api/types';
import { usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { ChoiceCards } from '../../components/ChoiceCards';
import { EmptyState } from '../../components/EmptyState';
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
  const [choices] = usePoll((client, signal) => client.setupChoices(signal), 'setup_choices');
  const [picked, setPicked] = useState<string | null>(null);
  const [levels, setLevels] = useState<Level[] | null>(null);
  const [types, setTypes] = useState<readonly MachineTypeDraft[]>([]);
  const edit = useDraftEdit(view, reload);
  const selected = picked ?? view.draft.schema;
  const offer = choices.kind === 'ready' ? choices.data : null;
  const template = offer?.templates.find((x) => x.id === view.draft.template) ?? null;
  const pack = offer?.schemas.find((s) => s.id === selected) ?? null;
  const shown = levels ?? levelsOf(pack);
  const shaped = !same(shown.map((l) => l.name), pack?.levels ?? []) || types.length > 0;
  const reset = () => { edit.clear(); setLevels(null); setTypes([]); };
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
  return (
    <form className="step-form" onSubmit={save} aria-label={t.step.schema}>
      <Show state={choices}>
        {(data) => data.schemas.length === 0 ? <EmptyState text={t.noSchemas} /> : <>
          <ChoiceCards
            label={t.schemaTiles}
            name="schema"
            selected={selected}
            onSelect={(id) => { reset(); setPicked(id); }}
            choices={data.schemas.map((s) => ({ id: s.id, title: s.id, flag: s.in_use ? t.inUse : null, detail: null }))}
          />
          {pack === null ? null : <>
            <div className="step-block">
              <div className="region-head">
                <h3 id="schema-levels" className="caption">{t.levelsInOrder}</h3>
                {shaped ? <button type="button" className="linkish" onClick={reset}>{t.reset}</button> : null}
              </div>
              <Levels levels={shown} onChange={(next) => { edit.clear(); setLevels(next); }} />
            </div>
            <div className="step-block">
              <h3 className="caption">{t.valueNamed}</h3>
              <p className="mono path">{same(shown.map((l) => l.name), pack.levels) ? pack.example : shown.map((l) => l.name).join(t.levelJoin)}</p>
            </div>
            {template === null || template.machine_kinds.length === 0 ? null : (
              <div className="step-block">
                <h3 className="caption">{t.fromTemplate(template.label)}</h3>
                <ul className="plain template-kinds">{template.machine_kinds.map((k) => <li key={k.name}><strong>{k.name}</strong> <span className="help">{k.measures.join(', ')}</span></li>)}</ul>
                {template.samples.length === 0 ? null : <><h3 className="caption">{t.samplesTitle}</h3>{template.samples.map((sample) => <p key={sample} className="mono path">{sample}</p>)}</>}
              </div>
            )}
            <div className="step-block">
              <h3 id="schema-types" className="caption">{t.machineTypes}</h3>
              <Types types={types} onChange={(next) => { edit.clear(); setTypes(next); }} />
            </div>
          </>}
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
    <ol className="levels" aria-labelledby="schema-levels">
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
