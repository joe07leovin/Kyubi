// Set up a site: a full page with its own address (v27 setup.html). The step list at the left is
// progress and summary in one; the current step alone is at the right with Back and the way on
// at its foot. Every step edits one set-up draft that the engine holds; Close keeps it; nothing
// runs until the reviewed draft is signed.
import { useContext, useEffect, useState } from 'react';
import type { SetupDraftView } from '../../api/types';
import { usePoll, useEngine } from '../../app/engine';
import { DraftCanLeave, DraftEdits, useDiscardGuard, useDraftEdits } from '../../app/dirtyDraft';
import { Show } from '../../app/Polled';
import { useUrlState } from '../../app/url';
import { ScreenHeader } from '../../components/ScreenHeader';
import { StepList, type StepItem, type StepState } from '../../components/StepList';
import { en } from '../../strings/en';
import { ConnectionStep } from './ConnectionStep';
import { CONNECT_PHASES, ConnectSystem, phaseOf } from './ConnectSystem';
import { KnowledgeStep } from './KnowledgeStep';
import { NameStep } from './NameStep';
import { SchemaStep } from './SchemaStep';
import { SignStep } from './SignStep';
import { TagsStep } from './TagsStep';
import { StepPage } from './StepPage';
import { STEPS, chosen, currentStep, firstOpen as openOf, missing, type StepId } from './steps';

const t = en.setup;

export function SetupScreen() {
  const [polled, reload] = usePoll((client, signal) => client.setupDraft(signal), 'setup_draft');
  // The last draft read stays on screen while a read of it is refused or not answered: the
  // steps (and a connection's open panel, with its buttons) are not drawn again from nothing
  // each time one read fails; the failure is said in its own line until a read answers.
  const [kept, setKept] = useState<Extract<typeof polled, { kind: 'ready' }> | null>(null);
  if (polled.kind === 'ready' && (kept?.data !== polled.data || kept.at !== polled.at)) { setKept(polled); }
  const state = polled.kind === 'ready' || kept === null ? polled : kept;
  const notRead = polled.kind === 'refused' ? en.refused[polled.code] : polled.kind === 'unreachable' ? en.unreachable.panel : null;
  const { now } = useEngine();
  const [typed, setTyped] = useState<string | null>(null);
  const draft = state.kind === 'ready' ? state.data.draft : null;
  const changed = draft?.changed ?? null;
  const savedRevision = state.kind === 'ready' ? state.data.view : undefined;
  const edits = useDraftEdits();
  const nameDirty = typed !== null && typed !== (draft?.site_name ?? '');
  const canLeave = useDiscardGuard(edits.dirty || nameDirty);
  return <>
    <ScreenHeader
      title={t.heading}
      actions={<>
        {draft === null ? null : <span className="help" title={savedRevision}>{changed === null ? t.draftKept : t.draftChanged(changed.by, en.at24(changed.at_ms, now()))}</span>}
        {edits.dirty || nameDirty ? <span className="field-problem" role="status">{en.unsaved.indicator}</span> : null}
        <a className="btn-2" href="#/site" aria-label={t.closeName}>{t.close}</a>
      </>}
    />
    {notRead === null || kept === null ? null : <p className="help" role="status">{notRead}</p>}
    <DraftCanLeave.Provider value={canLeave}><DraftEdits.Provider value={edits.register}><Show state={state}>
      {(view) => <Steps view={view} typed={typed} onType={setTyped} reload={reload} />}
    </Show></DraftEdits.Provider></DraftCanLeave.Provider>
  </>;
}

function Steps({ view, typed, onType, reload }: {
  readonly view: SetupDraftView;
  readonly typed: string | null;
  readonly onType: (value: string | null) => void;
  readonly reload: () => void;
}) {
  const canLeave = useContext(DraftCanLeave);
  const [asked, setStep] = useUrlState('step');
  // PROTOTYPE: Connect a system, opened from Add in Sources or Outputs, fills the step's page.
  const [connecting] = useUrlState('connect');
  const draft = view.draft;
  const firstOpen = openOf(draft);
  const at = (s: StepId) => STEPS.indexOf(s);
  const current = currentStep(asked, draft);
  // The open step is pinned in the address: finishing what a step needs never moves the page
  // on by itself; only the way on does.
  useEffect(() => {
    if (asked !== current) {
      setStep(current, true);
    }
  }, [asked, current, setStep]);
  const stateOf = (s: StepId): StepState => (s === current ? 'current' : at(s) < at(firstOpen) ? 'done' : 'later');
  const next = STEPS[at(current) + 1] ?? null;
  const previous = STEPS[at(current) - 1] ?? null;
  const steps: StepItem[] = STEPS.map((s) => {
    const st = stateOf(s);
    const value = chosen(s, draft);
    return {
      id: s,
      title: t.step[s],
      state: st,
      line: st === 'done' ? value : null,
      open: st === 'done' ? { name: t.open(t.step[s], value), onOpen: () => { if (canLeave()) { onType(null); setStep(s); } } } : undefined,
    };
  });
  const goTo = (s: StepId | null) => { setStep(s ?? ''); };
  const back = () => { if (canLeave()) { onType(null); goTo(previous); } };
  const onDone = () => { if (current === 'name' || canLeave()) { goTo(next); } };
  const label = next === null ? t.sign : t.nextTo(t.step[next]);
  const side = current === 'sources' ? t.sides.in : current === 'outputs' ? t.sides.out : null;
  const phase = side === null ? null : phaseOf(connecting);
  const position = t.position(at(current) + 1, STEPS.length, side === null ? t.step[current] : en.list([t.step[current], side]));
  const body = (() => {
    switch (current) {
      case 'name':
        return <NameStep view={view} typed={typed} onType={onType} reload={reload} onDone={onDone} label={label} />;
      case 'schema':
        return <SchemaStep view={view} reload={reload} back={back} onDone={onDone} label={label} />;
      case 'knowledge':
        return <KnowledgeStep back={back} onDone={onDone} />;
      case 'tags':
        return <TagsStep />;
      case 'sign':
        return <SignStep view={view} reload={reload} back={back} onChange={(s) => { goTo(s); }} />;
      case 'sources':
      case 'outputs':
        if (phase !== null) {
          return <ConnectSystem direction={current === 'sources' ? 'in' : 'out'} onSigned={() => { goTo('sign'); }} />;
        }
        return <ConnectionStep direction={current === 'sources' ? 'in' : 'out'} view={view} reload={reload} back={back} onDone={onDone} label={label} ready={missing(current, draft) === ''} />;
    }
  })();
  return (
    <div className="setup">
      <StepList label={t.steps} steps={steps} doneWord={t.done} tick={t.tick} />
      <StepPage key={current} title={t.step[current]} position={phase === null || side === null ? position : t.connect.position(CONNECT_PHASES.indexOf(phase) + 1, CONNECT_PHASES.length, t.connect.phases[phase], side)}>
        {body}
      </StepPage>
    </div>
  );
}
