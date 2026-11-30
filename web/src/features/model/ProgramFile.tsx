// Model › From drawings › a PLC file (v27 documents-plc.html, owner approved 2026-11-25): one
// PLC program file in three sections: the file and its one action (file it where Kyubi
// proposes), the machines it describes matched to the plant, and every finding once (a backup
// twin folded into what it copies), searched and paged by the engine. A place in a program is
// "line N" or "POU, line N", never a page.
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import type { DocumentFileView, ProgramMachineView } from '../../api/types';
import { queryKeys } from '../../api/queryKeys';
import { useEngineChange, type Outcome, refusedText } from '../../app/change';
import { useEngine, usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { Button } from '../../components/Button';
import { Pager } from '../../components/Pager';
import { StatusBadge } from '../../components/StatusBadge';
import { Table } from '../../components/Table';
import { Truncate } from '../../components/Truncate';
import { en } from '../../strings/en';
import { useConceptLabels } from '../../app/Concept';

const t = en.documents.file;

/** Where a proposal files to, as a person names it (`machine:press-1` is press-1). */
const target = (proposal: string) => proposal.slice(proposal.indexOf(':') + 1);

export function ProgramFile({ version, onBack }: { readonly version: string; readonly onBack: () => void }) {
  const { settings } = useEngine();
  const [search, setSearch] = useState<string | null>(null);
  const [pages, setPages] = useState<readonly number[]>([0]);
  // Kept here: a new page or search loads anew, the open list and the words stay.
  const [opened, setOpened] = useState(false);
  const [words, setWords] = useState('');
  const after = pages.at(-1) ?? 0;
  const [state, reload] = usePoll(
    (client, signal) => client.documentFile(version, search, after, settings.page_items, signal),
    JSON.stringify(['document-file', version, search, after, settings.page_items]),
  );
  return (
    <div className="doc-sections">
      {state.kind === 'ready' ? null : <button type="button" className="linkish" onClick={onBack}>{t.back}</button>}
      <Show state={state}>{(view) => <>
        <FileSection view={view} reload={reload} onBack={onBack} />
        <MachinesSection view={view} />
        <FindingsSection
          view={view}
          index={pages.length - 1}
          pageItems={settings.page_items}
          opened={opened}
          onToggle={setOpened}
          words={words}
          onWords={setWords}
          onSearch={(words) => { setSearch(words); setPages([0]); }}
          onPrevious={pages.length > 1 ? () => { setPages(pages.slice(0, -1)); } : null}
          onNext={view.next === null ? null : () => { const next = view.next; if (next !== null) { setPages([...pages, next]); } }}
        />
      </>}</Show>
    </div>
  );
}

/** The file and its one action. */
function FileSection({ view, reload, onBack }: { readonly onBack: () => void; readonly view: DocumentFileView; readonly reload: () => void }) {
  const { client } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const d = view.document;
  const targets = d.proposed.map(target);
  const file = () => {
    setBusy(true);
    void engineChange(() => client.reviewDocument(d.digest, d.version, true).then((review) => client.apply(review))).then(async (result) => {
      await cache.invalidateQueries({ queryKey: queryKeys.engine });
      setBusy(false);
      setOutcome(result);
      reload();
    });
  };
  return (
    <section className="doc-file" aria-labelledby="doc-file-name">
      <div className="doc-file-facts">
        <h3 id="doc-file-name" className="doc-file-name"><Truncate text={d.name} /></h3>
        <span className="file-kind">{en.documents.kinds[d.kind] ?? d.kind}</span>
        <p className="help">{t.meta(d.bytes, d.versions, d.versions)}</p>
      </div>
      <div className="doc-file-acts">
        <button type="button" className="linkish" onClick={onBack}>{t.back}</button>
        {d.decision !== null ? (
          <StatusBadge tone={d.decision.confirmed ? 'ok' : 'none'} label={d.decision.confirmed ? t.filed(d.decision.by) : t.declined(d.decision.by)} />
        ) : targets.length === 0 ? <span className="help">{t.nowhere}</span> : <>
          <span className="help">{t.unfiled}</span>
          <Button className="btn" data-primary busy={busy} onClick={file}>{t.fileTo(targets)}</Button>
        </>}
      </div>
      <div className="said doc-file-said">
        {outcome === null ? null : outcome.kind === 'done' ? <p role="status">{t.done}</p> : (
          <p role="alert">{outcome.kind === 'refused' ? refusedText(outcome) : en.unreachable.title}</p>
        )}
      </div>
    </section>
  );
}

/** The machines the program describes, as the plant knows them. */
function MachinesSection({ view }: { readonly view: DocumentFileView }) {
  const wordOf = useConceptLabels();
  const { settings } = useEngine();
  // Kyubi's proposed kinds, from the same look Decisions › Kinds reads; decided there.
  const [kinds] = usePoll((client, signal) => client.machineKindProposals(settings.page_items, signal), 'machine-kind-proposals');
  const proposals = kinds.kind === 'ready' ? kinds.data.items : [];
  const kindCell = (m: ProgramMachineView) => {
    if (m.machine === null) { return <span className="help">{t.kindNotInPlant}</span>; }
    const id = m.machine.id;
    const p = proposals.find((x) => x.machine.id === id);
    if (p?.best != null) {
      return <span className="two-line">
        <span>{t.kindProposed(p.best.kind, p.best.percent)}</span>
        {p.best.reasons[0] === undefined ? null : <small className="help"><Truncate text={p.best.reasons[0]} /></small>}
        <a href="#/decisions?filter=kinds" aria-label={t.decideKindOf(m.machine.label)}>{t.decideKind}</a>
      </span>;
    }
    if (p?.would_decide != null) { return <small className="help">{p.would_decide}</small>; }
    return m.machine.class === null ? <span className="help">{t.noKind}</span> : <span>{t.kindIs(wordOf(m.machine.class))}</span>;
  };
  return (
    <section aria-labelledby="doc-machines">
      <div className="sec-head"><h3 id="doc-machines" className="caption">{t.machines(view.machines.length + view.machines_not_shown)}</h3></div>
      {view.machines.length === 0 ? <p className="help">{t.noMachines}</p> : (
        <Table<ProgramMachineView>
          caption={t.machines(view.machines.length + view.machines_not_shown)}
          rows={view.machines}
          rowKey={(m) => m.instance}
          columns={[
            { key: 'machine', header: t.columns.machine, cell: (m) => <span className="two-line"><strong><Truncate text={m.machine?.label ?? m.instance} /></strong>{m.machine === null ? <small className="help">{t.notInPlant}</small> : null}</span> },
            { key: 'type', header: t.columns.type, cell: (m) => <span className="mono"><Truncate text={m.fb_type} /></span> },
            { key: 'sits', header: t.columns.sits, cell: (m) => <Truncate text={m.place} /> },
            { key: 'tags', header: t.columns.tags, cell: (m) => <span className="two-line">
              {m.tags.length === 0 ? <span className="help">{t.noTags}</span> : <span className="doc-tags">{m.tags.map((tag) => <span key={tag} className="mono">{tag}</span>)}</span>}
              {m.machine === null ? null : <small className="help">{t.ofTags(m.explained, m.tags_total)}</small>}
            </span> },
            { key: 'kind', header: t.columns.kind, cell: kindCell },
          ]}
        />
      )}
      {view.machines_not_shown > 0 ? <p className="help">{t.machinesMore(view.machines_not_shown)}</p> : null}
    </section>
  );
}

/** Every finding once, folded under its title line; searched and paged by the engine. */
function FindingsSection({ view, index, pageItems, opened, onToggle, words, onWords, onSearch, onPrevious, onNext }: {
  readonly view: DocumentFileView;
  readonly index: number;
  readonly pageItems: number;
  readonly opened: boolean;
  readonly onToggle: (open: boolean) => void;
  readonly words: string;
  readonly onWords: (words: string) => void;
  readonly onSearch: (words: string | null) => void;
  readonly onPrevious: (() => void) | null;
  readonly onNext: (() => void) | null;
}) {
  return (
    <section aria-label={t.all(view.total)}>
      <details className="disclosure" open={opened} onToggle={(e) => { onToggle(e.currentTarget.open); }}>
        <summary><span className="disclosure-title">{t.all(view.total)}</span><span className="help">{t.folded(view.folded)}</span></summary>
        <div className="disclosure-body">
          <form className="documents-search" role="search" onSubmit={(e) => { e.preventDefault(); onSearch(words.trim() === '' ? null : words.trim()); }}>
            <label htmlFor="doc-file-find" className="caption">{t.find}</label>
            <input id="doc-file-find" type="search" value={words} onChange={(e) => { onWords(e.target.value); }} />
            <button type="submit" className="btn-2">{en.documents.find}</button>
            <span className="help">{t.findHelp}</span>
          </form>
          {view.findings.length === 0 ? <p className="help">{t.noMatch}</p> : (
            <Table
              density="compact"
              caption={t.shown}
              rows={view.findings}
              rowKey={(f) => `${f.finding.kind}:${f.finding.subject}:${String(f.finding.page)}:${f.finding.value}`}
              columns={[
                { key: 'found', header: t.columnsAll.found, cell: (f) => <span><strong>{f.finding.subject}</strong> {en.documents.findingKinds[f.finding.kind] ?? f.finding.kind} <span className="mono">{f.finding.value}</span>{f.copies.length === 0 ? null : <small className="help doc-copy">{t.copies(f.copies)}</small>}</span> },
                { key: 'where', header: t.columnsAll.where, cell: (f) => <Truncate text={f.finding.place} /> },
                { key: 'by', header: t.columnsAll.by, cell: () => <span className="help">{t.reader}</span> },
              ]}
            />
          )}
          <Pager what={t.what} index={index} pageItems={pageItems} shown={view.findings.length} total={view.matching} onPrevious={onPrevious} onNext={onNext} />
        </div>
      </details>
    </section>
  );
}
