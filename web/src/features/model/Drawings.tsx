// Model › From drawings (v27 drawings.html): what each plant document says about the plant —
// found, why (page and reader), how sure — as proposals. Nothing changes until a person
// confirms; the decision goes through the Context port's review and apply and is sealed.
// Search finds passages across every page and always names the page. A PLC program opens as
// its file (ProgramFile, v27 documents-plc.html) at its own address.
import { Button } from '../../components/Button';
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import type { DocumentFindingView, DocumentView, DocumentsView } from '../../api/types';
import { useEngineChange, type Outcome, refusedText } from '../../app/change';
import { useEngine, usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { EmptyState } from '../../components/EmptyState';
import { Panel } from '../../components/Panel';
import { StatusBadge, type Tone } from '../../components/StatusBadge';
import { Table } from '../../components/Table';
import { Upload } from '../../components/Upload';
import { useUrlState } from '../../app/url';
import { en } from '../../strings/en';
import { queryKeys } from '../../api/queryKeys';
import { ProgramFile } from './ProgramFile';

const t = en.documents;
const SURE: Readonly<Record<string, Tone>> = { high: 'ok', medium: 'warn', low: 'none' };

export function Drawings() {
  const [opened, open] = useUrlState('document');
  if (opened !== '') {
    return <ProgramFile version={opened} onBack={() => { open(''); }} />;
  }
  return <List open={open} />;
}

function List({ open }: { readonly open: (version: string) => void }) {
  const { client, settings } = useEngine();
  const [words, setWords] = useState('');
  const [search, setSearch] = useState<string | null>(null);
  const [state, reload] = usePoll((client, signal) => client.documents(search, settings.page_items, signal), `documents:${search ?? ''}`);
  return (
    <Panel title={en.model.tabs.drawings} actions={<Upload client={client} label={en.r2.addDrawing} />}>
      <div className="panel-body">
      <form className="documents-search" role="search" onSubmit={(e) => { e.preventDefault(); setSearch(words.trim() === '' ? null : words.trim()); }}>
        <label htmlFor="documents-find" className="caption">{t.search}</label>
        <input id="documents-find" type="search" value={words} onChange={(e) => { setWords(e.target.value); }} />
        <button type="submit" className="btn-2">{t.find}</button>
        <span className="help">{t.searchHelp}</span>
      </form>
      <Show state={state}>{(view) => <Body view={view} searched={search !== null} reload={reload} open={open} />}</Show>
      </div>
    </Panel>
  );
}

function Body({ view, searched, reload, open }: { readonly view: DocumentsView; readonly searched: boolean; readonly reload: () => void; readonly open: (version: string) => void }) {
  return <>
    {searched ? (
      <section aria-label={t.search}>
        {view.passages.length === 0 ? <p className="help">{t.noPassage}</p> : (
          <ul className="plain documents-passages">
            {view.passages.map((p) => (
              <li key={`${p.version}:${String(p.page)}:${p.text}`}>
                <span className="caption">{t.passage(p.name, p.page)}</span>
                <blockquote>{p.text}</blockquote>
              </li>
            ))}
          </ul>
        )}
      </section>
    ) : null}
    {view.documents.length === 0 ? <EmptyState text={t.none} /> : view.documents.map((d) => (d.kind === 'plc' ? <ProgramRow key={d.version} document={d} open={open} /> : <Document key={d.version} document={d} reload={reload} />))}
    {view.not_shown > 0 ? <p className="help">{t.notShown(view.not_shown)}</p> : null}
    {view.refused.length > 0 ? (
      <section aria-label={t.refused}>
        <h3 className="caption">{t.refused}</h3>
        <ul className="plain">
          {view.refused.map((r) => <li key={r.name}><span className="mono">{r.name}</span> <span className="help">{r.reason}</span></li>)}
        </ul>
      </section>
    ) : null}
    <p className="help">{t.index(view.model, view.indexed, view.index_bytes)}</p>
  </>;
}

/** A PLC program in the list: what it is, and Open; its thousands of findings are in the file. */
function ProgramRow({ document: d, open }: { readonly document: DocumentView; readonly open: (version: string) => void }) {
  return (
    <section className="documents-one" aria-label={d.name}>
      <header className="documents-head">
        <h3 className="h3">{t.title(t.kinds[d.kind] ?? d.kind, d.name)}</h3>
        <span className="help">{t.adds(d.findings.length + d.not_shown)}</span>
        <button type="button" className="btn-2" aria-label={t.openOf(d.name)} onClick={() => { open(d.version); }}>{t.open}</button>
      </header>
    </section>
  );
}

function Document({ document: d, reload }: { readonly document: DocumentView; readonly reload: () => void }) {
  const { client } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const decide = (confirmed: boolean) => {
    setBusy(true);
    void engineChange(() => client.reviewDocument(d.digest, d.version, confirmed).then((review) => client.apply(review))).then(async (result) => {
      await cache.invalidateQueries({ queryKey: queryKeys.engine });
      setBusy(false);
      setOutcome(result);
      reload();
    });
  };
  const title = `${t.kinds[d.kind] ?? d.kind} · ${d.name}`;
  return (
    <section className="documents-one" aria-label={d.name}>
      <header className="documents-head">
        <h3 className="h3">{title}</h3>
        <span className="help">{t.about(t.meta(d.pages, d.bytes, d.versions), t.linked(d.links))}</span>
        {d.proposed.length === 0 || d.decision !== null ? null : <span className="documents-filing">{t.filesTo(d.proposed)}</span>}
      </header>
      <Table<DocumentFindingView>
        density="compact"
        caption={t.adds(d.findings.length + d.not_shown)}
        rows={d.findings}
        rowKey={(f) => `${f.item ?? ''}:${f.other_item ?? ''}:${f.kind}:${f.relationship ?? ''}:${f.subject}:${f.value}:${String(f.page)}:${f.place}`}
        columns={[
          { key: 'found', header: t.found, cell: (f) => <span><strong>{f.subject}</strong>{f.item === undefined ? null : <small className="help"> {t.sourceItem(f.item)}</small>} {f.relationship ?? t.findingKinds[f.kind] ?? f.kind} <span className="mono">{f.value}</span>{f.other_item === undefined ? null : <small className="help"> {t.sourceItem(f.other_item)}</small>}</span> },
          { key: 'why', header: t.why, cell: (f) => <span>{t.where(f.page, f.place)} <span className="help">{t.by(t.readers[f.how] ?? f.how)}</span>{f.status === undefined ? null : <small className="help"> {t.sourceStatus(f.status)}</small>}</span> },
          { key: 'sure', header: t.sure, cell: (f) => <StatusBadge tone={SURE[f.sure] ?? 'none'} label={t.sureWords[f.sure] ?? f.sure} /> },
        ]}
      />
      {d.not_shown > 0 ? <p className="help">{t.more(d.not_shown)}</p> : null}
      <div className="said">
        {outcome === null ? null : outcome.kind === 'done' ? <p role="status">{t.done}</p> : (
          <p role="alert">{outcome.kind === 'refused' ? refusedText(outcome) : en.unreachable.title}</p>
        )}
      </div>
      {d.decision === null ? (
        <footer className="documents-actions">
          <span className="help">{t.unchanged}</span>
          <button type="button" className="btn-2" disabled={busy} onClick={() => { decide(false); }}>{t.decline}</button>
          {/* Never confirm what was not seen (UX-04): only when every finding is on screen. */}
          {d.not_shown > 0 ? <span className="help" id={`unseen-${d.version}`}>{t.unseen(d.not_shown)}</span> : null}
          <Button className="btn" data-primary disabled={d.findings.length === 0 || d.not_shown > 0} aria-describedby={d.not_shown > 0 ? `unseen-${d.version}` : undefined} busy={busy} onClick={() => { decide(true); }}>{t.confirm(d.findings.length)}</Button>
        </footer>
      ) : (
        <StatusBadge tone={d.decision.confirmed ? 'ok' : 'none'} label={d.decision.confirmed ? t.confirmed(d.decision.by) : t.declined(d.decision.by)} />
      )}
    </section>
  );
}
