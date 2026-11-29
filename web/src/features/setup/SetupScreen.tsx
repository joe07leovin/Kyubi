// Set up a site: a full page with its own address (v27 setup.html). The step list at the left is
// progress and summary in one; the current step alone is at the right with Back and the way on
// at its foot. Every step edits one set-up draft that the engine holds; Close keeps it; nothing
// runs until the reviewed draft is signed.
import { useContext, useEffect, useState, type ReactNode } from 'react';
import type { SetupDraftView } from '../../api/types';
import { usePoll, useEngine } from '../../app/engine';
import { DraftCanLeave, DraftEdits, useDiscardGuard, useDraftEdits } from '../../app/dirtyDraft';
import { Show } from '../../app/Polled';
import { useUrlState } from '../../app/url';
import { ScreenHeader } from '../../components/ScreenHeader';
import { StepList, type StepItem, type StepState } from '../../components/StepList';
import { en } from '../../strings/en';
import { ConnectionStep } from './ConnectionStep';
import { NameStep } from './NameStep';
import { SchemaStep } from './SchemaStep';
import { SignStep } from './SignStep';
import { Tags } from '../../app/TagReview';
import { StepFoot, StepPage } from './StepPage';
import { STEPS, chosen, currentStep, firstOpen as openOf, missing, type StepId } from './steps';

import { useDraftEdit } from './useDraftEdit';
import { SiteSetupAsk } from './SiteSetupAsk';
import { SiteEntry } from './SiteEntry';
const t = en.setup;

export function SetupScreen() {
  const [start] = useUrlState('start');
  return start === 'site' || start === 'join' ? <SiteEntry join={start === 'join'} /> : <SetupDraftScreen />;
}

function SetupDraftScreen() {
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
  // One row above the step: when it was saved (who, on hover), an unsaved mark, and Close. While
  // the draft loads it stands alone; once it is there it shares the row with the steps.
  const actions = <>
    {draft === null ? null : <span className="help" title={changed === null ? savedRevision : t.draftBy(changed.by, en.at24(changed.at_ms, now()))}>{changed === null ? t.draftKept : t.draftChanged(en.at24(changed.at_ms, now()))}</span>}
    {edits.dirty || nameDirty ? <span className="field-problem" role="status">{en.unsaved.indicator}</span> : null}
    <a className="btn-2" href="#/site" aria-label={t.closeName}>{t.close}</a>
  </>;
  return <>
    <ScreenHeader title={t.heading} actions={state.kind === 'ready' ? undefined : actions} />
    {notRead === null || kept === null ? null : <p className="help" role="status">{notRead}</p>}
    <DraftCanLeave.Provider value={canLeave}><DraftEdits.Provider value={edits.register}><Show state={state}>
      {(view) => <Steps view={view} typed={typed} onType={setTyped} reload={reload} actions={actions} />}
    </Show></DraftEdits.Provider></DraftCanLeave.Provider>
  </>;
}

function Steps({ view, typed, onType, reload, actions }: {
  readonly view: SetupDraftView;
  readonly typed: string | null;
  readonly onType: (value: string | null) => void;
  readonly reload: () => void;
  readonly actions: ReactNode;
}) {
  const canLeave = useContext(DraftCanLeave);
  const [asked, setStep] = useUrlState('step');
  const [showAsk, setShowAsk] = useState(false);
  const fromAsk: readonly StepId[] = view.draft.unchecked_ask ?? [];
  const review = useDraftEdit(view, reload);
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
      title: fromAsk.includes(s) ? [t.step[s], t.siteAsk.from].join(' · ') : t.step[s],
      state: st,
      line: st === 'done' ? value : null,
      open: st === 'done' ? { name: t.open(t.step[s], value), onOpen: () => { if (canLeave()) { onType(null); setStep(s); } } } : undefined,
    };
  });
  const goTo = (s: StepId | null) => { setStep(s ?? ''); };
  const back = () => { if (canLeave()) { onType(null); goTo(previous); } };
  const onDone = () => {
    if (!canLeave()) { return; }
    if ((current === 'sources' || current === 'outputs') && fromAsk.includes(current)) {
      review.submit({ edit: 'check_ask_step', step: current }, () => { goTo(next); });
    } else { goTo(next); }
  };
  const label = next === null ? t.sign : t.nextTo(t.step[next]);
  const heading = current === 'sign' ? (draft.site_name && firstOpen === 'sign' ? t.readyToStart(draft.site_name) : t.reviewSetup) : t.stepHeading[current];
  const body = (() => {
    switch (current) {
      case 'name':
        return <NameStep view={view} typed={typed} onType={onType} reload={reload} onDone={() => { goTo(next); }} label={label} />;
      case 'schema':
        return <SchemaStep view={view} reload={reload} back={back} onDone={onDone} label={label} />;
      case 'tags':
        return <><Tags /><StepFoot back={back} label={label} disabled={false} onGo={onDone} /></>;
      case 'sign':
        return <SignStep view={view} reload={reload} back={back} onChange={(s) => { goTo(s); }} />;
      case 'sources':
      case 'outputs':
        return <ConnectionStep direction={current === 'sources' ? 'in' : 'out'} view={view} reload={reload} back={back} onDone={onDone} label={label} ready={missing(current, draft) === ''} />;
    }
  })();
  return (
    <div className="setup">
      <div className="setup-head">
        <StepList label={t.steps} steps={steps} doneWord={t.done} tick={t.tick} />
        <div className="acts">
          {/* Describing the plant is a way to start: it fills every step, so it is offered on the
              first step only; later steps show what it filled ("from Ask") for review. */}
          {current === 'name' ? <button className="btn-2 site-ask-toggle" type="button" aria-expanded={showAsk} onClick={() => { setShowAsk(!showAsk); }}>{t.siteAsk.title}</button> : null}
          {actions}
        </div>
      </div>
      <div className="site-setup-body">{showAsk && current === 'name' && <SiteSetupAsk view={view} reload={reload} onNameFilled={() => { onType(null); }} />}
      {review.problem && <p role="alert">{review.problem}</p>}
      <StepPage key={current} title={t.step[current]} headingText={heading} shown={current === 'sign'}>
        {body}
      </StepPage></div>
    </div>
  );
}
