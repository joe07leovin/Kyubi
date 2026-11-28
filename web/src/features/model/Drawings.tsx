// Model › From drawings (v27 drawings.html): what each plant document says about the plant —
// found, why (page and reader), how sure — as proposals. Nothing changes until a person
// confirms; the decision goes through the Context port's review and apply and is sealed.
// Search finds passages across every page and always names the page. A PLC program opens as
// its file (ProgramFile, v27 documents-plc.html) at its own address.
import { Button } from '../../components/Button';
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import type { DocumentView, DocumentsView } from '../../api/types';
import { useEngineChange, type Outcome, refusedText } from '../../app/change';
import { useEngine, usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { EmptyState } from '../../components/EmptyState';
import { StatusBadge } from '../../components/StatusBadge';
import { Upload } from '../../components/Upload';
import { useUrlState } from '../../app/url';
import { en } from '../../strings/en';
import { queryKeys } from '../../api/queryKeys';
import { DocumentDiagram } from './DocumentDiagram';
import { DocumentItems } from './DocumentItems';
import { ProgramFile } from './ProgramFile';

const t = en.documents;
const MATCH = 'item-machine:';

/** A proposed pair of a document item and a plant machine, as the two names a person reads. */
function matches(proposed: readonly string[]): readonly (readonly [string, string])[] {
  return proposed.flatMap((link) => {
    if (!link.startsWith(MATCH)) { return []; }
    try {
      const read: unknown = JSON.parse(link.slice(MATCH.length));
      if (Array.isArray(read)) {
        const parts: readonly unknown[] = read;
        const [item, machine, ...more] = parts;
        if (more.length === 0 && typeof item === 'string' && typeof machine === 'string') { return [[item, machine.split('/').join(' / ')] as const]; }
      }
    } catch { /* shown with the other places, as written */ }
    return [];
  });
}

/** The other places a document is proposed to be filed. */
function places(proposed: readonly string[]): readonly string[] {
  const paired = new Set(matches(proposed).map(([item]) => item));
  return proposed.filter((link) => !link.startsWith(MATCH) || paired.size === 0);
}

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
    <section className="documents" aria-label={en.model.tabs.drawings}>
      <header className="documents-top">
        <h2>{en.model.tabs.drawings}</h2>
        <form className="documents-search" role="search" onSubmit={(e) => { e.preventDefault(); setSearch(words.trim() === '' ? null : words.trim()); }}>
          <input id="documents-find" className="input" type="search" aria-label={t.search} placeholder={t.search} title={t.searchHelp} value={words} onChange={(e) => { setWords(e.target.value); }} />
          <button type="submit" className="btn-2">{t.find}</button>
        </form>
        <Upload client={client} label={en.r2.addDrawing} help={false} />
      </header>
      <Show state={state}>{(view) => <Body view={view} searched={search !== null} reload={reload} open={open} />}</Show>
    </section>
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
        {d.decision !== null ? null : matches(d.proposed).map(([item, machine]) => <span key={item} className="documents-filing">{t.items.match(item, machine)}</span>)}
        {d.decision !== null || places(d.proposed).length === 0 ? null : <span className="documents-filing">{t.filesTo(places(d.proposed))}</span>}
      </header>
      <p className="help">{t.items.summary(d.findings.length + d.not_shown, [...new Set(d.findings.map((f) => t.readers[f.how] ?? f.how))])}</p>
      <DocumentDiagram version={d.version} name={d.name} />
      <DocumentItems findings={d.findings} caption={t.adds(d.findings.length + d.not_shown)} />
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
