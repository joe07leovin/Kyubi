// Set up a site: a full page with its own address. The step list at the left is progress and
// summary in one; the current step alone is at the right with Back / Continue at its bottom
// right. Short steps sit with the list as one centred block; wide steps (tables) use the full
// width. Every step edits one set-up draft that the engine holds; Close keeps it; nothing runs
// until the reviewed draft is signed.
import { useEffect, useState } from 'react';
import type { SetupDraftView } from '../../api/types';
import { usePoll, useEngine } from '../../app/engine';
import { Show } from '../../app/Polled';
import { useUrlState } from '../../app/url';
import { EmptyState } from '../../components/EmptyState';
import { ScreenHeader } from '../../components/ScreenHeader';
import { StepList, type StepItem, type StepState } from '../../components/StepList';
import { en } from '../../strings/en';
import { ConnectionStep } from './ConnectionStep';
import { NameStep } from './NameStep';
import { SchemaStep } from './SchemaStep';
import { SignStep } from './SignStep';
import { TagsStep } from './TagsStep';
import { StepPage } from './StepPage';
import { STEPS, chosen, currentStep, firstOpen as openOf, isWide, missing, type StepId } from './steps';

const t = en.setup;

export function SetupScreen() {
  const [state, reload] = usePoll((client, signal) => client.setupDraft(signal), 'setup_draft');
  const { now } = useEngine();
  const [typed, setTyped] = useState<string | null>(null);
  const [asked] = useUrlState('step');
  const draft = state.kind === 'ready' ? state.data.draft : null;
  const site = (typed ?? draft?.site_name ?? '').trim() || t.unnamed;
  const changed = draft?.changed ?? null;
  return (
    <div className="setup-frame" data-width={draft !== null && isWide(currentStep(asked, draft)) ? 'wide' : 'short'}>
      <ScreenHeader
        title={t.title(site)}
        sub={draft === null ? undefined : changed === null ? t.notKept : t.kept(changed.by, en.at24(changed.at_ms, now()))}
        actions={<a className="btn-2" href="#/" aria-label={t.closeName}>{t.close}</a>}
      />
      <Show state={state}>
        {(view) => <Steps view={view} typed={typed} onType={setTyped} reload={reload} />}
      </Show>
    </div>
  );
}

function Steps({ view, typed, onType, reload }: {
  readonly view: SetupDraftView;
  readonly typed: string | null;
  readonly onType: (value: string | null) => void;
  readonly reload: () => void;
}) {
  const [asked, setStep] = useUrlState('step');
  const [mode, setMode] = useUrlState('mode');
  const draft = view.draft;
  const firstOpen = openOf(draft);
  const at = (s: StepId) => STEPS.indexOf(s);
  const current = currentStep(asked, draft);
  // The open step is pinned in the address: finishing what a step needs never moves the page
  // on by itself; only Continue does.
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
    const need = missing(s, draft);
    return {
      id: s,
      title: t.step[s],
      state: st,
      line: st === 'done' ? value : st === 'current' ? (need === '' ? t.ready : t.next(need)) : null,
      open: st === 'done' ? { name: t.open(t.step[s], value), onOpen: () => { setMode(''); setStep(s); } } : undefined,
    };
  });
  const goTo = (s: StepId | null) => { setStep(s ?? ''); };
  const back = () => { goTo(previous); };
  const onDone = () => { goTo(next); };
  const label = next === null ? t.sign : t.go;
  const aside = mode === 'ask' || mode === 'template' ? mode : null;
  const body = (() => {
    switch (current) {
      case 'name':
        return <NameStep view={view} typed={typed} onType={onType} reload={reload} onDone={onDone} label={label} />;
      case 'schema':
        return <SchemaStep view={view} reload={reload} back={back} onDone={onDone} label={label} />;
      case 'tags':
        return <TagsStep back={back} onDone={onDone} label={label} />;
      case 'sign':
        return <SignStep view={view} reload={reload} back={back} onChange={(s) => { goTo(s); }} />;
      case 'sources':
      case 'outputs':
        return <ConnectionStep direction={current === 'sources' ? 'in' : 'out'} view={view} reload={reload} back={back} onDone={onDone} label={label} ready={missing(current, draft) === ''} />;
    }
  })();
  return (
    <div className="setup">
      <StepList
        label={t.steps}
        steps={steps}
        doneWord={t.done}
        tick={t.tick}
        foot={<>
          <button type="button" className="linkish" aria-pressed={mode === 'template'} onClick={() => { setMode('template'); }}>{t.template}</button>
          <button type="button" className="linkish" aria-pressed={mode === 'ask'} onClick={() => { setMode('ask'); }}>{t.ask}</button>
        </>}
      />
      {aside !== null ? (
        <StepPage key={aside} title={aside === 'ask' ? t.ask : t.template}>
          <EmptyState text={aside === 'ask' ? t.askMissing : t.templateMissing} />
          <div className="step-foot">
            <button type="button" className="btn" data-primary onClick={() => { setMode(''); }}>{t.toForm}</button>
          </div>
        </StepPage>
      ) : (
        <StepPage key={current} title={t.step[current]} guide={t.guide[current]} reason={t.reason[current]}>
          {body}
        </StepPage>
      )}
    </div>
  );
}
