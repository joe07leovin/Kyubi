// Ask for a rule (v27 ask-rules-live.html): the sentence in the Ask panel, the draft at the
// right of the Rules screen as cards that fill in while the answer streams, then the checked
// draft with what to confirm. The draft's job is page state (the `ask` URL parameter); its
// answers come through the one engine cache, polled while it is being drafted.
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useState, type ReactNode } from 'react';
import type { AskDraftView, AskSetupView, DocumentUploaded, RuleCard } from '../../api/types';
import { base64 } from '../../api/upload';
import { useEngine, usePoll } from '../../app/engine';
import { useUrlState } from '../../app/url';
import { CheckedText, type Checked } from '../../app/CheckedText';
import { en } from '../../strings/en';
import { queryKeys } from '../../api/queryKeys';

const t = en.rules;
const c = en.checking;
/** How often a draft being written is asked for again. */
const DRAFT_POLL_MS = 400;
const MS_PER_SECOND = 1000;

const seconds = (ms: number) => `${(ms / MS_PER_SECOND).toFixed(1)} s`;

/** The draft of the job in the URL, polled while it is being written. */
export function useAskDraft(lastJob = ''): { readonly job: string; readonly draft: AskDraftView | null; readonly clear: () => void } {
  const { client } = useEngine();
  const [job, setJob] = useUrlState('ask', lastJob);
  const query = useQuery({
    queryKey: queryKeys.askJob(job),
    enabled: job !== '',
    retry: false,
    refetchOnWindowFocus: false,
    queryFn: ({ signal }) => client.askDraft(job, signal),
    refetchInterval: (q) => (q.state.data?.state === 'drafting' ? DRAFT_POLL_MS : false),
  });
  return { job, draft: job === '' ? null : (query.data ?? null), clear: () => { setJob(''); } };
}

/** The Ask panel's part on the Rules screen: the sentence and the files sent with it, then what to confirm. */
export function AskRule() {
  const { client } = useEngine();
  const [, setJob] = useUrlState('ask');
  const [lastJob, rememberJob] = useState('');
  const { draft, job } = useAskDraft(lastJob);
  const [setup] = usePoll((c, signal) => c.askSetup(signal), 'ask-setup');
  const [sentence, setSentence] = useState('');
  const [files, setFiles] = useState<readonly DocumentUploaded[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // A red name blocks sending the rule; amber and blue are notes.
  const [checked, setChecked] = useState<Checked>({ errors: 0, notes: 0 });
  const blocked = busy || sentence.trim() === '' || checked.errors > 0;
  const start = (event: { preventDefault: () => void }) => {
    event.preventDefault();
    setBusy(true);
    setProblem(null);
    client
      .askStart(sentence.trim(), files.map((f) => f.version))
      .then((handle) => { rememberJob(handle.id); setJob(handle.id); setSentence(''); setFiles([]); })
      .catch(() => { setProblem(t.ask.failed); })
      .finally(() => { setBusy(false); });
  };
  return (
    <>
      <div className="ask-body">
        {draft === null
          ? <div className="ask-suggestions"><button type="button" className="btn-2" onClick={() => { setSentence(en.notifications.ruleExample); }}>{en.notifications.ruleExample}</button></div>
          : <><blockquote className="asked"><p>{draft.sentence}</p></blockquote><AskStatus draft={draft} />
            {draft.state === 'ready' ? <a href={`#/rules?ask=${encodeURIComponent(job)}`}>{en.notifications.openDraft}</a> : null}</>}
        {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
      </div>
      <div className="ask-files">
        {files.length === 0 ? null : (
          <ul aria-label={t.ask.attached}>
            {files.map((f) => (
              <li key={f.version} className="chip">
                {f.name}
                <button type="button" className="chip-x" aria-label={t.ask.remove(f.name)} onClick={() => { setFiles(files.filter((x) => x.version !== f.version)); }}>{en.setup.removeMark}</button>
              </li>
            ))}
          </ul>
        )}
        {setup.kind === 'ready' ? <Attach limits={setup.data} files={files} onAttached={setFiles} onProblem={setProblem} /> : null}
      </div>
      <form className="ask-input" onSubmit={start}>
        <CheckedText id="ask-text" label={t.ask.label} hideLabel context="rule" value={sentence} placeholder={t.ask.placeholder} onChange={setSentence} onChecked={setChecked} onEnter={() => { if (!blocked) { start({ preventDefault: () => undefined }); } }} />
        {sentence.trim() === '' ? null : <p className="help" role="status">{checked.errors > 0 ? c.toFix(checked.errors) : checked.notes > 0 ? c.readyNotes : c.ready}</p>}
        <button type="submit" className="btn" data-primary disabled={blocked}>{t.ask.start}</button>
      </form>
    </>
  );
}

/** Attach text files: each is checked against the engine's bounds, then goes through the one document upload. */
function Attach({ limits, files, onAttached, onProblem }: {
  readonly limits: AskSetupView;
  readonly files: readonly DocumentUploaded[];
  readonly onAttached: (files: readonly DocumentUploaded[]) => void;
  readonly onProblem: (problem: string | null) => void;
}) {
  const { client } = useEngine();
  const [busy, setBusy] = useState(false);
  const chosen = async (picked: readonly File[]) => {
    onProblem(null);
    if (files.length + picked.length > limits.upload_per_question) {
      onProblem(t.ask.tooMany(limits.upload_per_question));
      return;
    }
    setBusy(true);
    const kept = [...files];
    for (const file of picked) {
      const type = file.type === '' && file.name.endsWith('.md') ? 'text/markdown' : file.type;
      if (!limits.upload_types.includes(type)) {
        onProblem(t.ask.notText(file.name));
        continue;
      }
      if (file.size > limits.upload_bytes) {
        onProblem(t.ask.tooLarge(file.name, limits.upload_bytes));
        continue;
      }
      try {
        const view = await client.uploadDocument({ name: file.name, kind: null, from: null, content: await base64(file) });
        if (!kept.some((k) => k.version === view.version)) { kept.push(view); }
      } catch {
        onProblem(t.ask.uploadFailed(file.name));
      }
    }
    onAttached(kept);
    setBusy(false);
  };
  // The file input is the control (keyboard and screen readers reach it); its label is drawn as a button.
  return (
    <label className="linkish ask-attach" data-disabled={busy || undefined}>
      {t.ask.attach}
      <input type="file" className="sr-only" disabled={busy} multiple accept={limits.upload_types.join(',')} onChange={(e) => { const picked = Array.from(e.target.files ?? []); e.target.value = ''; void chosen(picked); }} />
    </label>
  );
}

function AskStatus({ draft }: { readonly draft: AskDraftView }) {
  if (draft.state === 'drafting') {
    return <p role="status">{t.ask.drafting(seconds(draft.elapsed_ms))}</p>;
  }
  if (draft.state === 'failed') {
    return <p className="field-problem" role="alert">{t.ask.failed} {draft.problem}</p>;
  }
  if (draft.state === 'kept') {
    return <p role="status">{t.ask.kept}</p>;
  }
  return draft.assumptions.length === 0 ? <p>{t.ask.nothingToConfirm}</p> : (
    <>
      <p>{t.ask.left}</p>
      <ul className="ask-confirm">{draft.assumptions.map((a) => <li key={a}>{a}</li>)}</ul>
    </>
  );
}

const card = (text: string): RuleCard => ({ text, detail: null, now: null, state: 'idle' });

/** The draft at the right of the Rules screen: the asked sentence, then the cards known so far. */
export function AskDraftReview({ cards: Cards }: { readonly cards: (props: { readonly title: string; readonly cards: readonly RuleCard[] }) => ReactNode }) {
  const { client } = useEngine();
  const cache = useQueryClient();
  const { job, draft, clear } = useAskDraft();
  const [sending, setSending] = useState(false);
  if (draft === null) {
    return null;
  }
  const keep = () => {
    setSending(true);
    void client.askKeep(job).finally(() => {
      setSending(false);
      void cache.invalidateQueries({ queryKey: queryKeys.askJob(job) });
    });
  };
  const sections: [string, string | null][] = [[t.forEach, draft.for_each], [t.when, draft.when], [t.onlyIf, draft.only_if], [t.then, draft.then]];
  return (
    <section className="rule-detail" aria-label={t.ask.draftOf}>
      <div className="rule-head">
        <p className="caption">{t.draftHead}</p>
        <div className="acts">
          <button type="button" className="btn-2" onClick={clear}>{t.discard}</button>
          <button type="button" className="btn" data-primary disabled={draft.state !== 'ready' || sending} onClick={keep}>{t.send}</button>
        </div>
      </div>
      <blockquote className="asked">
        <p>{draft.sentence}</p>
        <footer className="help">{draft.state === 'drafting' ? t.ask.drafting(seconds(draft.elapsed_ms)) : t.ask.drafted(seconds(draft.elapsed_ms), draft.provider)}</footer>
      </blockquote>
      <div className="auto">
        {sections.filter(([, text]) => text !== null).map(([title, text]) => <Cards key={title} title={title} cards={[card(text ?? '')]} />)}
      </div>
    </section>
  );
}
