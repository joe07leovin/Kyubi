// The Schemas tab (v27 schemas.html): one model, named for each reader. The list on the left;
// the selected schema's names, one signal in every schema, and its file to edit, upload or
// remove on the right. Every change is reviewed on the view it was read from, then applied.
import { Button } from '../../components/Button';
import { useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import type { SchemaChange, SchemasView, SignalRef } from '../../api/types';
import { Show } from '../../app/Polled';
import { useEngineChange, type Outcome, refusedText } from '../../app/change';
import { useEngine, usePages, usePoll } from '../../app/engine';
import { useUrlState } from '../../app/url';
import { CursorControls } from '../../components/CursorControls';
import { EmptyState } from '../../components/EmptyState';
import { ListDetail } from '../../components/ListDetail';
import { Panel } from '../../components/Panel';
import { Table } from '../../components/Table';
import { InlineAsk } from '../../components/InlineAsk';
import { useTextDraft } from '../../app/textDraft';
import { en } from '../../strings/en';
import { queryKeys } from '../../api/queryKeys';

const t = en.schemas;

function useSchemaChange(): { readonly busy: boolean; readonly said: Outcome | null; readonly run: (view: string, id: string, c: SchemaChange) => void } {
  const { client } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Outcome | null>(null);
  return {
    busy,
    said,
    run: (view, id, c) => {
      setBusy(true);
      setSaid(null);
      void engineChange(() => client.reviewSchema(view, id, c).then((review) => client.applySchema(review))).then(async (outcome) => {
        await cache.invalidateQueries({ queryKey: queryKeys.engine });
        setBusy(false);
        setSaid(outcome);
      });
    },
  };
}

function SameSignal({ signal }: { readonly signal: SignalRef }) {
  const [state] = usePoll((client, abort) => client.signalNames(signal, abort), `signal-names:${signal.source}:${signal.address}`);
  return <Show state={state}>{(view) => (
    <Table density="compact" caption={t.sameSignal(`${view.signal.source} ${view.signal.address}`)} rows={view.names} rowKey={(n) => n.schema} columns={[
      { key: 'schema', header: t.sameColumns.schema, cell: (n) => n.schema },
      { key: 'name', header: t.sameColumns.name, cell: (n) => (n.name === null ? t.noName : <span className="mono">{n.name}</span>) },
    ]} />
  )}</Show>;
}

function Editor({ view, id, text }: { readonly view: string; readonly id: string; readonly text: string }) {
  const [draft, setDraft] = useState(text);
  // Ask for a schema: the engine drafts it and checks it against the model; it fills the editor.
  const ask = useTextDraft({ start: (c, sentence) => c.askSchemaStart(sentence), draft: (c, job) => c.askSchemaDraft(job) }, setDraft, { drafting: t.drafting, drafted: t.drafted });
  const save = useSchemaChange();
  const draftId = /^id\s*=\s*"([^"]*)"/m.exec(draft)?.[1] ?? id;
  return <Panel title={t.edit} sub={t.editHelp}>
    <div className="panel-body">
      <InlineAsk id="schema-ask" label={t.ask} placeholder={t.askHelp} button={t.draft} ask={ask} />
      <textarea className="input mono" aria-label={t.edit} rows={7} value={draft} onChange={(e) => { setDraft(e.target.value); }} />
      <label className="btn-2">{t.upload}<input type="file" className="sr-only" aria-label={t.upload} accept=".toml,text/plain" onChange={(e) => { void e.target.files?.[0]?.text().then(setDraft); }} /></label>
      <Button className="btn" data-primary busy={save.busy} onClick={() => { save.run(view, draftId, { change: 'put', text: draft }); }}>{t.save}</Button>
      {id === '' ? null : <button type="button" className="btn-2" disabled={save.busy} onClick={() => { save.run(view, id, { change: 'remove' }); }}>{t.remove}</button>}
      {save.said === null ? null : <p className={save.said.kind === 'done' ? 'state state-ok' : 'field-problem'} role="status">{save.said.kind === 'done' ? t.saved : save.said.kind === 'refused' ? refusedText(save.said) : en.unreachable.title}</p>}
    </div>
  </Panel>;
}

function Selected({ view, id }: { readonly view: SchemasView; readonly id: string }) {
  const { settings } = useEngine();
  const pages = usePages(`schema:${id}`);
  const [signal, setSignal] = useState<SignalRef | null>(null);
  const [state] = usePoll((client, abort) => client.schema(id, { after: pages.after, limit: settings.page_items }, abort), JSON.stringify(['schema', id, pages.after, settings.page_items]));
  return <Show state={state}>{(names) => <>
    <Panel title={names.schema.title} sub={`${t.template(names.schema.template)} · ${t.sentBy(names.schema.outputs)}`}>
      {names.schema.problem === null ? null : <p className="field-problem">{names.schema.problem}</p>}
      {names.page.items.length === 0 ? <EmptyState text={t.namesEmpty} /> : <Table density="compact" caption={t.names} rows={names.page.items} rowKey={(n) => n.name} columns={[
        { key: 'name', header: t.nameColumns.name, cell: (n) => <button type="button" className="link mono" onClick={() => { setSignal(n.signal); }}>{n.name}</button> },
        { key: 'signal', header: t.nameColumns.signal, cell: (n) => `${n.signal.source} ${n.signal.address}` },
      ]} />}
      <CursorControls label={t.names} previous={pages.index === 0 ? null : pages.previous} next={names.page.next === null ? null : () => { if (names.page.next !== null) { pages.next(names.page.next); } }} />
    </Panel>
    {signal === null ? null : <Panel title={t.sameSignal(`${signal.source} ${signal.address}`)}><SameSignal signal={signal} /></Panel>}
    <Editor key={`${id}:${view.view}`} view={view.view} id={id} text={names.text} />
  </>}</Show>;
}

export function Schemas() {
  const [selected, setSelected] = useUrlState('schema');
  const [state] = usePoll((client, abort) => client.schemas(abort), 'schemas');
  return <Show state={state}>{(view) => <ListDetail variant="list" list={<Panel title={t.list} sub={t.listSub} actions={<button type="button" className="btn-2" onClick={() => { setSelected('new'); }}>{t.add}</button>}>
    {view.items.length === 0 ? <EmptyState text={t.empty} /> : <ul className="plain">{view.items.map((s) => (
      <li key={s.id}><button type="button" className="machine-select" aria-current={selected === s.id ? 'true' : undefined} onClick={() => { setSelected(s.id); }}>
        <span>{s.title}</span><small>{t.line(s.signals, s.outputs)}</small>
      </button></li>
    ))}</ul>}
  </Panel>} detail={selected === 'new' || selected === '' ? <Editor key={`new:${view.view}`} view={view.view} id="" text={t.newText} /> : <Selected key={selected} view={view} id={selected} />} />}</Show>;
}
