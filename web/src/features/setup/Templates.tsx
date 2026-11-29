// The Name step's "Start from" (v27 greenfield.html): the site templates as package-style cards
// (picture, name, what it starts, tags), and the optional stack the chosen template offers.
import type { SetupDraftView, TemplateChoice } from '../../api/types';
import { AdapterCards } from '../../components/AdapterCards';
import { en } from '../../strings/en';
import type { DraftEdit } from './useDraftEdit';

const t = en.setup;

export function Templates({ templates, view, edit }: {
  readonly templates: readonly TemplateChoice[];
  readonly view: SetupDraftView;
  readonly edit: DraftEdit;
}) {
  const chosen = templates.find((x) => x.id === view.draft.template) ?? null;
  const toggle = (starter: string, on: boolean) => {
    const now = view.draft.stack.filter((s) => s !== starter);
    edit.submit({ edit: 'stack', starters: on ? [...now, starter] : now }, () => undefined);
  };
  return <>
    <section className="plate" aria-labelledby="start-from">
      <h3 id="start-from" className="plate-title">{t.templates(templates.length)}</h3>
      <AdapterCards
        label={t.templates(templates.length)}
        selected={view.draft.template}
        onPick={(id) => { const pick = templates.find((x) => x.id === id); if (pick !== undefined) { edit.submit({ edit: 'template', id: pick.id, schema: pick.schema }, () => undefined); } }}
        cards={templates.map((x) => ({ id: x.id, title: x.label, version: '', description: x.description, icon: x.card?.icon }))}
      />
      {chosen && <details><summary>{t.setupDetails}</summary><p>{t.templateLine(chosen.schema, chosen.machine_kinds.length)}</p></details>}
    </section>
    {chosen === null || chosen.stack.length === 0 ? null : (
      <fieldset className="stack-choices">
        <legend className="caption">{t.stackTitle}</legend>
        {chosen.stack.map((starter) => (
          <label key={starter} className="stored-check">
            <input type="checkbox" checked={view.draft.stack.includes(starter)} disabled={edit.busy} onChange={(e) => { toggle(starter, e.target.checked); }} />
            {t.starters[starter] ?? starter}
          </label>
        ))}
      </fieldset>
    )}
  </>;
}
