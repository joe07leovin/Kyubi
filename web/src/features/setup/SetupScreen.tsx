// Set up a site, the Form (v26 #setup, "Open Form"): six steps over one set-up draft that the
// engine holds. Each step edits the draft through the engine's set-up port; nothing runs until
// the reviewed draft is signed. Ask mode keeps its place with a plain "not available" state.
import { useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import type { SetupDraftView } from '../../api/types';
import { change } from '../../app/change';
import { usePoll, useEngine } from '../../app/engine';
import { Show } from '../../app/Polled';
import { useSite } from '../../app/site';
import { useUrlState } from '../../app/url';
import { EmptyState } from '../../components/EmptyState';
import { ScreenHeader } from '../../components/ScreenHeader';
import { StepList, type StepItem, type StepState } from '../../components/StepList';
import { StepProgress } from '../../components/StepProgress';
import { TextField } from '../../components/TextField';
import { ViewTabs } from '../../components/ViewTabs';
import { en } from '../../strings/en';

const t = en.setup;
const STEPS = ['name', 'schema', 'sources', 'tags', 'outputs', 'sign'] as const;
type StepId = (typeof STEPS)[number];

/** What a step still needs before the next one; empty when it is done. */
function missing(step: StepId, draft: SetupDraftView['draft']): string {
  return step === 'name' && draft.site_name !== null ? '' : t.missing[step];
}

function stepOf(value: string): StepId | null {
  return STEPS.find((s) => s === value) ?? null;
}

export function SetupScreen() {
  const [state, reload] = usePoll((client, signal) => client.setupDraft(signal), 'setup_draft');
  const [mode, setMode] = useUrlState('mode', 'form');
  const [typed, setTyped] = useState<string | null>(null);
  const shown = (draft: SetupDraftView['draft'] | null) => (typed ?? draft?.site_name ?? '').trim() || t.unnamed;
  const tabs = <ViewTabs label={t.modes} tabs={[{ id: 'ask', label: t.ask }, { id: 'form', label: t.form }]} selected={mode === 'ask' ? 'ask' : 'form'} onSelect={setMode} />;
  return (
    <>
      <ScreenHeader title={t.title(shown(state.kind === 'ready' ? state.data.draft : null))} sub={t.sub} actions={tabs} />
      {mode === 'ask' ? (
        <section className="setup-ask" aria-label={t.ask}>
          <EmptyState text={t.askMissing} />
          <button type="button" className="btn" data-primary onClick={() => { setMode('form'); }}>{t.openForm}</button>
        </section>
      ) : (
        <Show state={state}>
          {(view) => <Form view={view} site={shown(view.draft)} typed={typed} onType={setTyped} reload={reload} />}
        </Show>
      )}
    </>
  );
}

function Form({ view, site, typed, onType, reload }: {
  readonly view: SetupDraftView;
  readonly site: string;
  readonly typed: string | null;
  readonly onType: (value: string | null) => void;
  readonly reload: () => void;
}) {
  const [asked, setStep] = useUrlState('step');
  const [collector] = useSite();
  const draft = view.draft;
  const firstOpen = STEPS.find((s) => missing(s, draft) !== '') ?? 'sign';
  const reachable = (s: StepId) => STEPS.indexOf(s) <= STEPS.indexOf(firstOpen);
  const wanted = stepOf(asked);
  const current: StepId = wanted !== null && reachable(wanted) ? wanted : firstOpen;
  const stateOf = (s: StepId): StepState => (s === current ? 'current' : reachable(s) && STEPS.indexOf(s) < STEPS.indexOf(firstOpen) ? 'done' : 'later');
  const chosen = (s: StepId) => (s === 'name' ? draft.site_name : null);
  const next = STEPS[STEPS.indexOf(current) + 1] ?? null;
  const steps: StepItem[] = STEPS.map((s, at) => {
    const st = stateOf(s);
    const before = STEPS[at - 1];
    return {
      id: s,
      title: t.step[s],
      state: st,
      summary: st === 'done' ? chosen(s) : st === 'later' && before !== undefined ? t.after(t.step[before]) : null,
      change: st === 'done' ? { label: t.change, name: t.changeStep(t.step[s]), onChange: () => { setStep(s); } } : undefined,
    };
  });
  return (
    <div className="setup">
      <div className="setup-main">
        <StepList label={t.steps} steps={steps}>
          <div className="step-guide">
            <p className="help">{t.guide[current]}</p>
            <details>
              <summary>{t.why}</summary>
              <p className="help">{t.reason[current]}</p>
            </details>
          </div>
          {current === 'name' ? (
            <NameStep view={view} site={site} typed={typed} onType={onType} reload={reload} next={next} onDone={() => { setStep(next ?? ''); }} />
          ) : (
            <>
              <EmptyState text={en.unavailable} />
              <StepFoot hint={t.next(t.missing[current])} label={next === null ? t.sign : t.go(t.step[next])} disabled />
            </>
          )}
        </StepList>
      </div>
      <StepProgress
        title={site === t.unnamed ? t.newSoFar : t.soFar(site)}
        steps={STEPS.map((s) => {
          const st = stateOf(s);
          return {
            id: s,
            title: t.step[s],
            state: st,
            word: st === 'done' ? t.done : st === 'current' ? t.now : null,
            hint: st === 'done' ? chosen(s) : st === 'current' ? (missing(s, draft) === '' ? t.ready : t.next(missing(s, draft))) : null,
          };
        })}
      >
        <div className="progress-block">
          <h3 className="caption">{t.readsWith}</h3>
          <p className="help">{t.noSource}</p>
          {collector.kind === 'ready' ? <p className="kyubi-box">{t.kyubiOn(collector.data.overview.collector)}</p> : null}
          <h3 className="caption">{t.sendsWith}</h3>
          <p className="help">{t.noOutput}</p>
        </div>
      </StepProgress>
    </div>
  );
}

function StepFoot({ hint, label, disabled }: { readonly hint: string; readonly label: string; readonly disabled: boolean }) {
  return (
    <div className="step-foot">
      <p className="help" aria-live="polite">{hint}</p>
      <button type="submit" className="btn" data-primary disabled={disabled}>{label}</button>
    </div>
  );
}

function NameStep({ view, site, typed, onType, reload, next, onDone }: {
  readonly view: SetupDraftView;
  readonly site: string;
  readonly typed: string | null;
  readonly onType: (value: string | null) => void;
  readonly reload: () => void;
  readonly next: StepId | null;
  readonly onDone: () => void;
}) {
  const { client, settings, now } = useEngine();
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
  const changed = view.draft.changed;
  return (
    <form className="step-form" onSubmit={save} aria-label={t.step.name}>
      <TextField id="site-name" label={t.siteName} placeholder={t.example} value={value} error={problem} onChange={(v) => { setProblem(null); onType(v); }} />
      <p className="help">{changed === null ? t.notKept : t.kept(changed.by, en.when(changed.at_ms, now()))}</p>
      <div className="plan">
        <p className="plan-title">{t.plan(site)}</p>
        <EmptyState text={t.planMissing} />
      </div>
      <StepFoot hint={name === '' ? t.next(t.missing.name) : ''} label={busy ? t.saving : next === null ? t.sign : t.go(t.step[next])} disabled={name === '' || busy} />
    </form>
  );
}
