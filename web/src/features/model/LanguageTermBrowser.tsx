import { useQueryClient } from '@tanstack/react-query';
import { useRef, useState } from 'react';
import type { LanguageDecision, LanguageReviewRow, LanguageTermsQuery } from '../../api/types';
import { useEngine, usePoll } from '../../app/engine';
import { queryKeys } from '../../api/queryKeys';
import { useEngineChange, refusedText, type Outcome } from '../../app/change';
import { WordingActions } from './WordingActions';
import { Show } from '../../app/Polled';
import { CursorControls } from '../../components/CursorControls';
import { EmptyState } from '../../components/EmptyState';
import { Select } from '../../components/Select';
import { ViewTabs } from '../../components/ViewTabs';
import { en } from '../../strings/en';
import { LanguageTerms } from './LanguageTerms';

import './languages.css';

const t = en.languages;
type Filters = Omit<LanguageTermsQuery, 'after' | 'limit'>;
function isTermType(value: string): value is keyof typeof t.types {
  return Object.hasOwn(t.types, value);
}
const states = (['to_review', 'accepted', 'all'] as const).map((id) => ({ id, label: t.states[id] }));

function displayRow(row: LanguageReviewRow) {
  const words = row.accepted === null ? row.candidates : [row.accepted];
  const evidence = words.map((word) => word.provenance.map((source) =>
    [source.source, source.source_id, source.version, source.licence].filter(Boolean).join(' · ')).join(', '));
  const attribution = row.acceptance;
  return { id: row.id, term: row.base_label, kind: t.types[row.group],
    group: row.accepted === null ? row.confidence : 'accepted' as const,
    wording: words.map((word) => word.label).join(' / '),
    candidateEvidence: row.accepted === null ? words.map((word, i) => evidence[i] && <p key={row.candidate_digests[i]}>{[word.label, evidence[i]].join(' · ')}</p>) : null,
    evidence: <>{Array.from(new Set(words.flatMap((word) => word.provenance.map((source) => source.source)))).join(', ')}
      {attribution && <small>{[attribution.by, new Date(attribution.at_ms).toLocaleString()].join(' · ')}</small>}</> };
}

function TermPage({ filters }: { readonly filters: Filters }) {
  const { settings, client } = useEngine();
  const limit = settings.page_items;
  const change = useEngineChange();
  const cache = useQueryClient();
  const pending = useRef(false);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  async function submit(revision: string, decision: LanguageDecision) {
    if (pending.current) { return false; }
    pending.current = true;
    setBusy(true);
    setOutcome(null);
    try {
      const result = await change(() => client.reviewLanguage(revision, decision).then((review) => client.apply(review)));
      setOutcome(result);
      await cache.invalidateQueries({ queryKey: queryKeys.engine });
      return result.kind === 'done';
    } finally {
      pending.current = false;
      setBusy(false);
    }
  }
  const [history, setHistory] = useState<readonly number[]>([]);
  const query = { ...filters, limit, after: history.at(-1) ?? null };
  const [state] = usePoll((client, signal) => client.languageTerms(query, signal), JSON.stringify(['language_terms', query]));
  return <Show state={state}>{({ items, next, revision }) => <>
    {outcome && <p role="status">{outcome.kind === 'done' ? t.wordingSaved : outcome.kind === 'refused' ? refusedText(outcome) : en.unreachable.panel}</p>}
    {items.length === 0 ? <EmptyState text={t.emptyTerms} /> :
      <LanguageTerms language={filters.language} busy={busy} rows={items.map((row) => ({
        ...displayRow(row), bulkEligible: row.candidate_digests.length === 1,
        actions: <WordingActions key={revision} row={row} language={filters.language} busy={busy} submit={(decision) => submit(revision, decision)} />,
      }))} onReviewGroup={(ids) => {
        const rows = items.flatMap((item) => ids.includes(item.id) && item.candidate_digests.length === 1 && item.candidate_digests[0] !== undefined
          ? [{ id: item.id, digest: item.candidate_digests[0] }] : []).sort((a, b) => a.id - b.id);
        if (rows.length === ids.length && rows.length > 0) { void submit(revision, { operation: 'language_accept_group', language: filters.language, rows }); }
      }} />}
    <CursorControls label={t.terms} previous={history.length === 0 ? null : () => { setHistory(history.slice(0, -1)); }}
      next={next === null ? null : () => { setHistory([...history, next]); }} />
  </>}</Show>;
}

export function LanguageTermBrowser({ language }: { readonly language: string }) {
  const [state, setState] = useState<Filters['state']>('to_review');
  const [group, setGroup] = useState<Filters['group']>(null);
  const [search, setSearch] = useState('');
  const filters = { language, state, group, search: search.trim() || null };
  return <section className="languages" aria-label={t.terms}><h2>{language}</h2>
    <div className="language-toolbar">
      <ViewTabs tabs={states} selected={state} onSelect={setState} label={t.terms} />
      <input id="language-search" className="input" type="search" aria-label={t.searchTerms} placeholder={t.searchTerms} value={search} onChange={(event) => { setSearch(event.target.value); }} />
      <Select aria-label={t.typeFilter} value={group ?? ''} onChange={(event) => {
        const value = event.target.value;
        setGroup(isTermType(value) ? value : null);
      }}><option value="">{t.allTypes}</option>{Object.entries(t.types).map(([id, label]) => <option key={id} value={id}>{label}</option>)}</Select>
    </div><TermPage key={JSON.stringify(filters)} filters={filters} />
  </section>;
}
