// Set up a site: a full page with its own address. The step list at the left is progress and
// summary in one; the current step alone is at the right with Back / Continue at its bottom
// right. Every step edits one set-up draft that the engine holds; Close keeps it; nothing runs
// until the reviewed draft is signed. "Start from a template" and "Ask instead" sit at the foot
// of the list and say plainly that they are not available in this version.
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import type { SetupDraftView } from '../../api/types';
import { change } from '../../app/change';
import { usePoll, useEngine } from '../../app/engine';
import { Show } from '../../app/Polled';
import { useUrlState } from '../../app/url';
import { EmptyState } from '../../components/EmptyState';
import { ScreenHeader } from '../../components/ScreenHeader';
import { StepList, type StepItem, type StepState } from '../../components/StepList';
import { TextField } from '../../components/TextField';
import { en } from '../../strings/en';

const t = en.setup;
const STEPS = ['name', 'schema', 'sources', 'tags', 'outputs', 'sign'] as const;
type StepId = (typeof STEPS)[number];
type Draft = SetupDraftView['draft'];

/** What a step still needs before the next one; empty when it is done. */
function missing(step: StepId, draft: Draft): string {
  return step === 'name' && draft.site_name !== null ? '' : t.missing[step];
}

function stepOf(value: string): StepId | null {
  return STEPS.find((s) => s === value) ?? null;
}

export function SetupScreen() {
  const [state, reload] = usePoll((client, signal) => client.setupDraft(signal), 'setup_draft');
  const { now } = useEngine();
  const [typed, setTyped] = useState<string | null>(null);
  const draft = state.kind === 'ready' ? state.data.draft : null;
  const site = (typed ?? draft?.site_name ?? '').trim() || t.unnamed;
  const changed = draft?.changed ?? null;
  return (
    <>
      <ScreenHeader
        title={t.title(site)}
        sub={draft === null ? undefined : changed === null ? t.notKept : t.kept(changed.by, en.when(changed.at_ms, now()))}
        actions={<a className="btn-2" href="#/" aria-label={t.closeName}>{t.close}</a>}
      />
      <Show state={state}>
        {(view) => <Steps view={view} typed={typed} onType={setTyped} reload={reload} />}
      </Show>
    </>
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
  const firstOpen = STEPS.find((s) => missing(s, draft) !== '') ?? 'sign';
  const at = (s: StepId) => STEPS.indexOf(s);
  const wanted = stepOf(asked);
  const current: StepId = wanted !== null && at(wanted) <= at(firstOpen) ? wanted : firstOpen;
  const stateOf = (s: StepId): StepState => (s === current ? 'current' : at(s) < at(firstOpen) ? 'done' : 'later');
  const chosen = (s: StepId) => (s === 'name' ? draft.site_name : null);
  const next = STEPS[at(current) + 1] ?? null;
  const previous = STEPS[at(current) - 1] ?? null;
  const steps: StepItem[] = STEPS.map((s) => {
    const st = stateOf(s);
    const value = chosen(s) ?? '';
    return {
      id: s,
      title: t.step[s],
      state: st,
      line: st === 'done' ? value : st === 'current' ? (missing(s, draft) === '' ? t.ready : t.next(missing(s, draft))) : null,
      open: st === 'done' ? { name: t.open(t.step[s], value), onOpen: () => { setMode(''); setStep(s); } } : undefined,
    };
  });
  const goTo = (s: StepId | null) => { setStep(s ?? ''); };
  const aside = mode === 'ask' || mode === 'template' ? mode : null;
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
          {current === 'name' ? (
            <NameStep view={view} typed={typed} onType={onType} reload={reload} onDone={() => { goTo(next); }} />
          ) : (
            <>
              <EmptyState text={en.unavailable} />
              <StepFoot back={previous === null ? null : () => { goTo(previous); }} label={next === null ? t.sign : t.go} disabled />
            </>
          )}
        </StepPage>
      )}
    </div>
  );
}

/** The one thing on the right: the step's title (the focal point), what it asks, its body. */
function StepPage({ title, guide, reason, children }: { readonly title: string; readonly guide?: string; readonly reason?: string; readonly children: ReactNode }) {
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    // A step opened after the page itself takes the focus, so the keyboard lands on it.
    if (document.activeElement?.tagName !== 'H1') {
      heading.current?.focus();
    }
  }, []);
  return (
    <section className="step-page" aria-label={title}>
      <h2 ref={heading} className="step-title" tabIndex={-1}>{title}</h2>
      {guide === undefined ? null : <p>{guide}</p>}
      {reason === undefined ? null : (
        <details>
          <summary>{t.why}</summary>
          <p className="help">{reason}</p>
        </details>
      )}
      {children}
    </section>
  );
}

function StepFoot({ back, label, disabled }: { readonly back: (() => void) | null; readonly label: string; readonly disabled: boolean }) {
  return (
    <div className="step-foot">
      {back === null ? null : <button type="button" className="btn-2" onClick={back}>{t.back}</button>}
      <button type="submit" className="btn" data-primary disabled={disabled}>{label}</button>
    </div>
  );
}

function NameStep({ view, typed, onType, reload, onDone }: {
  readonly view: SetupDraftView;
  readonly typed: string | null;
  readonly onType: (value: string | null) => void;
  readonly reload: () => void;
  readonly onDone: () => void;
}) {
  const { client, settings } = useEngine();
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const value = typed ?? view.draft.site_name ?? '';
  const name = value.trim();
  const save = (event: { preventDefault: () => void }) => {
    event.preventDefault();
    if (name === '' || busy) {
      return;
    }
    if (name === view.draft.site_name) {
      onType(null);
      onDone();
      return;
    }
    setBusy(true);
    setProblem(null);
    const wait = () => new Promise<void>((resolve) => { window.setTimeout(resolve, settings.refresh_ms); });
    void change(client, () => client.reviewSetup(view.view, { edit: 'site_name', name }).then((review) => client.applySetup(review)), wait).then(async (outcome) => {
      await cache.invalidateQueries({ queryKey: ['engine', 'setup_draft'] });
      setBusy(false);
      if (outcome.kind === 'done') {
        onType(null);
        onDone();
        return;
      }
      if (outcome.kind === 'unreachable') {
        setProblem(en.unreachable.title);
        return;
      }
      if (outcome.code === 'conflict') {
        onType(null);
        reload();
      }
      setProblem(outcome.code === 'conflict' ? t.conflict : outcome.code === 'invalid_request' ? t.badName : en.refused[outcome.code]);
    });
  };
  return (
    <form className="step-form" onSubmit={save} aria-label={t.step.name}>
      <TextField id="site-name" label={t.siteName} placeholder={t.example} value={value} error={problem} onChange={(v) => { setProblem(null); onType(v); }} />
      <StepFoot back={null} label={busy ? t.saving : t.go} disabled={name === '' || busy} />
    </form>
  );
}
