import { useState } from 'react';
import type { LanguageReviewRow, LanguageTermsQuery } from '../../api/types';
import { useEngine, usePoll } from '../../app/engine';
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
    evidence: <>{evidence.map((value, i) => value && <div key={JSON.stringify([words[i], value])}>{value}</div>)}
      {attribution && <small>{[attribution.by, new Date(attribution.at_ms).toLocaleString()].join(' · ')}</small>}</> };
}

function TermPage({ filters }: { readonly filters: Filters }) {
  const limit = useEngine().settings.page_items;
  const [history, setHistory] = useState<readonly number[]>([]);
  const query = { ...filters, limit, after: history.at(-1) ?? null };
  const [state] = usePoll((client, signal) => client.languageTerms(query, signal), JSON.stringify(['language_terms', query]));
  return <Show state={state}>{({ items, next }) => <>
    {items.length === 0 ? <EmptyState text={t.emptyTerms} /> :
      <LanguageTerms language={filters.language} busy={false} rows={items.map(displayRow)} />}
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
