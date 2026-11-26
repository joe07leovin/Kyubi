// Ask the data: a question in the Ask panel, the query Kyubi drafts for it shown as written,
// and its answer once a person runs it. Only one read-only query over the read sides is ever
// run, and it is on record before it runs. The draft's and the answer's jobs are page state
// (the `data-ask` and `data-run` URL parameters); both come through the one engine cache.
import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import type { DataAnswerView, DataValue } from '../../api/types';
import { Table } from '../../components/Table';
import { useEngine } from '../../app/engine';
import { useUrlState } from '../../app/url';
import { CheckedText } from '../../app/CheckedText';
import { within } from '../../lib/timers';
import { en } from '../../strings/en';

const t = en.data;
/** How often a draft or an answer still being made is asked for again. */
const POLL_MS = 400;
const MS_PER_SECOND = 1000;
const seconds = (ms: number) => `${(ms / MS_PER_SECOND).toFixed(1)} s`;

const shown = (value: DataValue) => (value === null ? t.none : String(value));

/** The Ask panel's part on every screen but Rules: ask, see the query, run it. */
export function AskData({ attach }: { readonly attach?: React.ReactNode }) {
  const { client, settings, now } = useEngine();
  const [lastDraft, rememberDraft] = useState('');
  const [lastRun, rememberRun] = useState('');
  const [draftJob, setDraftJob] = useUrlState('data-ask', lastDraft);
  const [runJob, setRunJob] = useUrlState('data-run', lastRun);
  const [sentence, setSentence] = useState('');
  const [asked, setAsked] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const views = useQuery({ queryKey: ['engine', 'data-views'], retry: false, queryFn: ({ signal }) => client.dataViews(signal) });
  const draft = useQuery({
    queryKey: ['engine', 'data-ask', draftJob],
    enabled: draftJob !== '',
    retry: false,
    refetchOnWindowFocus: false,
    queryFn: ({ signal }) => within(settings.change_wait_ms, (deadline) => client.askDataDraft(draftJob, AbortSignal.any([signal, deadline]))),
    refetchInterval: (q) => (q.state.status !== 'error' && q.state.data?.state === 'drafting' ? POLL_MS : false),
  });
  const answer = useQuery({
    queryKey: ['engine', 'data-run', runJob],
    enabled: runJob !== '',
    retry: false,
    refetchOnWindowFocus: false,
    queryFn: ({ signal }) => within(settings.change_wait_ms, (deadline) => client.dataAnswer(runJob, AbortSignal.any([signal, deadline]))),
    refetchInterval: (q) => (q.state.status !== 'error' && q.state.data?.state === 'running' ? POLL_MS : false),
  });
  const ask = (event: { preventDefault: () => void }) => {
    event.preventDefault();
    setBusy(true);
    setProblem(null);
    client
      .askDataStart(sentence.trim())
      .then((handle) => { setAsked(sentence.trim()); rememberDraft(handle.id); rememberRun(''); setDraftJob(handle.id); setRunJob(''); setSentence(''); })
      .catch(() => { setProblem(t.askFailed); })
      .finally(() => { setBusy(false); });
  };
  const run = (sql: string) => {
    setBusy(true);
    setProblem(null);
    client
      .dataRun(sql)
      .then((handle) => { rememberRun(handle.id); setRunJob(handle.id); })
      .catch(() => { setProblem(t.runFailed); })
      .finally(() => { setBusy(false); });
  };
  if (views.isError) {
    return <div className="ask-body"><p>{t.unavailable}</p></div>;
  }
  const current = draft.data ?? null;
  return (
    <>
      <div className="ask-body">
        {draft.isError ? <>
          {(current?.sentence ?? asked) === '' ? null : <blockquote className="asked"><p>{current?.sentence ?? asked}</p></blockquote>}
          <ReadIssue title={t.draftStopped} job={draftJob} at={draft.dataUpdatedAt} now={now()}
            busy={draft.isFetching} retry={() => { void draft.refetch(); }} />
        </> : current === null ? <><p>{t.intro}</p><div className="ask-suggestions">{en.notifications.examples.map((question) =>
          <button key={question} type="button" className="btn-2" onClick={() => { setSentence(question); }}>{question}</button>)}</div></> : (
          <>
            <blockquote className="asked"><p>{current.sentence}</p></blockquote>
            {current.state === 'drafting' ? <p role="status">{t.drafting(seconds(current.elapsed_ms))}</p> : null}
            {current.state === 'failed' ? <p className="field-problem" role="alert">{t.notDrafted} {current.problem}</p> : null}
            {current.state === 'ready' && current.text !== null ? (
              <>
                <p className="caption">{t.query(current.provider)}</p>
                <pre className="command-help" aria-label={t.queryLabel}>{current.text}</pre>
                <div className="acts"><button type="button" className="btn-2" disabled={busy || answer.isError || answer.data?.state === 'running'} onClick={() => { run(current.text ?? ''); }}>{t.run}</button></div>
              </>
            ) : null}
          </>
        )}
        {answer.isError ? <ReadIssue title={t.resultStopped} job={runJob} at={answer.dataUpdatedAt} now={now()}
          busy={answer.isFetching} retry={() => { void answer.refetch(); }} />
          : answer.data === undefined ? null : <Answer answer={answer.data} />}
        {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
        {views.data === undefined ? null : (
          <details>
            <summary>{t.canRead(views.data.views.length)}</summary>
            <ul>{views.data.views.map((v) => <li key={v.name}><span className="mono">{v.name}</span>{en.r3.colon}{v.description}</li>)}</ul>
          </details>
        )}
      </div>
      <form className="ask-input" onSubmit={ask}>
        <CheckedText id="ask-data-text" label={t.label} hideLabel context="ask" value={sentence} placeholder={t.placeholder} onChange={setSentence} onEnter={() => { if (!busy && sentence.trim() !== '') { ask({ preventDefault: () => undefined }); } }} />
        <div className="ask-submit">{attach}<button type="submit" className="btn" data-primary disabled={busy || sentence.trim() === ''}>{t.ask}</button></div>
      </form>
    </>
  );
}

function ReadIssue({ title, job, at, now, busy, retry }: {
  readonly title: string; readonly job: string; readonly at: number; readonly now: number;
  readonly busy: boolean; readonly retry: () => void;
}) {
  return <div className="stack">
    <p className="field-problem" role="alert">{title}</p>
    <p className="caption">{t.job(job)} {at === 0 ? t.noUpdate : t.lastUpdate(en.when(at, now))}</p>
    <button type="button" className="btn-2" disabled={busy} onClick={retry}>{t.retryRead}</button>
  </div>;
}

function Answer({ answer }: { readonly answer: DataAnswerView }) {
  if (answer.state === 'running') {
    return <p role="status">{t.running(seconds(answer.elapsed_ms))}</p>;
  }
  if (answer.state === 'refused') {
    return <p className="field-problem" role="alert">{t.refused} {answer.refused}</p>;
  }
  const cut = answer.views.filter((v) => !v.complete).map((v) => v.view);
  const rows = answer.rows.map((cells, index) => ({ index, cells }));
  return (
    <>
      <Table
        density="compact"
        caption={t.answered(answer.rows.length, seconds(answer.elapsed_ms))}
        columns={answer.columns.map((name, i) => ({ key: `${String(i)}-${name}`, header: name, cell: (row: { readonly cells: readonly DataValue[] }) => shown(row.cells[i] ?? null), align: typeof answer.rows[0]?.[i] === 'number' ? 'end' as const : 'start' as const }))}
        rows={rows}
        rowKey={(row) => String(row.index)}
      />
      {answer.truncated === null ? null : <p className="help">{t.truncated(answer.truncated)}</p>}
      {cut.length === 0 ? null : <p className="help">{t.cut(cut.join(', '))}</p>}
    </>
  );
}
