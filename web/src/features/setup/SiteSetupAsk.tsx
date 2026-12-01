import { useState } from 'react';
import type { SetupChoices, SetupDraftView, SetupEdit } from '../../api/types';
import { usePoll } from '../../app/engine';
import { DraftRejected, useTextDraft } from '../../app/textDraft';
import { Button } from '../../components/Button';
import { en } from '../../strings/en';
import { freeName } from './ConnectionStep';
import type { StepId } from './steps';
import { useDraftEdit } from './useDraftEdit';

const t = en.setup.siteAsk;
interface Choice { step: StepId; label: string; edit: SetupEdit }
function strings(values: unknown): values is string[] {
  return Array.isArray(values) && values.every((value) => typeof value === 'string');
}

interface Plan { name: string | null; template: string | null; schema: string | null; sources: string[]; outputs: string[] }
function parsePlan(text: string): Plan {
  let plan: unknown = null;
  try { plan = JSON.parse(text); } catch { throw new DraftRejected(t.invalid); }
  if (typeof plan !== 'object' || plan === null || !('sources' in plan) || !strings(plan.sources)
    || !('outputs' in plan) || !strings(plan.outputs)
    || !('name' in plan) || !(plan.name === null || typeof plan.name === 'string')
    || !('template' in plan) || !(plan.template === null || typeof plan.template === 'string')
    || !('schema' in plan) || !(plan.schema === null || typeof plan.schema === 'string')) {
    throw new DraftRejected(t.invalid);
  }
  return { name: plan.name, template: plan.template, schema: plan.schema, sources: plan.sources, outputs: plan.outputs };
}

function choicesFor(plan: Plan, offer: SetupChoices, view: SetupDraftView): Choice[] {
  const draft = view.draft;
  const choices: Choice[] = [];
  const name = plan.name?.trim() ?? '';
  if (name && draft.site_name !== name) { choices.push({ step: 'name', label: name, edit: { edit: 'site_name', name } }); }
  const template = offer.templates.find((item) => item.id === plan.template);
  const changeTemplate = template && template.id !== draft.template;
  if (changeTemplate) { choices.push({ step: 'name', label: template.label, edit: { edit: 'template', id: template.id, schema: template.schema } }); }
  const schema = offer.schemas.find((item) => item.id === plan.schema);
  if (schema && schema.id !== (changeTemplate ? template.schema : draft.schema)) {
    choices.push({ step: 'schema', label: schema.title, edit: { edit: 'schema', pack: schema.id } });
  }
  const taken = [...draft.sources, ...draft.outputs].map((c) => c.id);
  for (const [step, direction, ids] of [['sources', 'in', plan.sources], ['outputs', 'out', plan.outputs]] as const) {
    for (const id of new Set(ids)) {
      const pack = offer.adapters.find((p) => p.id === id && p.direction === direction);
      if (!pack || draft[step].some((c) => c.adapter === id)) { continue; }
      const connection = freeName(pack, taken);
      taken.push(connection);
      choices.push({ step, label: pack.setup.label, edit: { edit: 'add', direction, id: connection, adapter: pack.id, version: pack.version } });
    }
  }
  return choices;
}

export function SiteSetupAsk({ view, reload, onNameFilled }: {
  readonly view: SetupDraftView;
  readonly reload: () => void;
  readonly onNameFilled: () => void;
}) {
  const [state] = usePoll((client, signal) => client.setupChoices(signal), 'setup_choices');
  // The plan and the Ask job the engine issued for it: the engine takes each edit from that job.
  const [asked, setAsked] = useState<{ readonly plan: Plan; readonly job: string } | null>(null);
  const plan = asked?.plan ?? null;
  const [sentence, setSentence] = useState('');
  const edit = useDraftEdit(view, reload, asked?.job ?? null);
  const ask = useTextDraft({ start: (client, paragraph) => client.askSiteStart(paragraph),
    draft: (client, job) => client.askFieldDraft(job) }, (text, job) => { setAsked({ plan: parsePlan(text), job }); }, t);
  const choices = plan && state.kind === 'ready' ? choicesFor(plan, state.data, view) : [];
  return <aside className="plate" aria-label={t.title}>
    <label>{t.title}<textarea className="input" value={sentence} onChange={(e) => { setSentence(e.target.value); setAsked(null); }} disabled={ask.busy || edit.busy} /></label>
    <Button className="btn-2" busy={ask.busy} disabled={edit.busy || !sentence.trim()} onClick={() => { setAsked(null); ask.run(sentence); }}>{t.draft}</Button>
    {ask.said && <p role="status">{ask.said}</p>}
    {plan && state.kind === 'ready' && (choices.length ? <><ul>{choices.map((choice) =>
      <li key={JSON.stringify(choice.edit)}>{en.list([en.setup.step[choice.step], choice.label])}</li>)}</ul>
      <Button className="btn" busy={edit.busy} onClick={() => { edit.chain(choices.map((c) => c.edit), () => {
        setAsked(null); reload();
      }, undefined, (saved) => {
        if (saved.edit === 'site_name') { onNameFilled(); }
      }); }}>{t.apply}</Button></> : <p>{t.noChanges}</p>)}
    {edit.problem && <p role="alert">{edit.problem}</p>}
  </aside>;
}
