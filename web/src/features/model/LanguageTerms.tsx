import { useState, type ReactNode } from 'react';
import { usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { EmptyState } from '../../components/EmptyState';
import { Button } from '../../components/Button';
import { Table } from '../../components/Table';
import { en } from '../../strings/en';

type Group = 'sure' | 'likely' | 'unknown' | 'accepted' | 'refused';

interface TermRow {
  readonly id: number;
  readonly term: string;
  readonly kind: string;
  readonly group: Group;
  readonly wording: ReactNode;
  readonly evidence: ReactNode;
  readonly candidateEvidence?: ReactNode;
  readonly actions?: ReactNode;
  readonly bulkEligible?: boolean;
}

function TermDetail({ language, id }: { readonly language: string; readonly id: number }) {
  const t = en.languages;
  const [state] = usePoll((client, signal) => client.languageTerm(language, id, signal),
    `language-term:${language}:${String(id)}`);
  return <Show state={state}>{({ wording }) => wording === null
    ? <EmptyState text={t.missingWording(language)} />
    : <dl>
      <dt>{t.columns.wording}</dt><dd>{wording.label}</dd>
      {wording.synonyms.length > 0 && <><dt>{t.synonyms}</dt><dd>{wording.synonyms.join(', ')}</dd></>}
      {wording.provenance.length > 0 && <><dt>{t.columns.evidence}</dt><dd><ul>{wording.provenance.map((source) =>
        <li key={JSON.stringify([source.source, source.source_id, source.version, source.licence])}>{[source.source, source.source_id, source.version, source.licence].filter(Boolean).join(' · ')}</li>)}</ul></dd></>}
    </dl>}</Show>;
}

export function LanguageTerms({ language, rows, busy, onReviewGroup }: {
  readonly language: string;
  readonly rows: readonly TermRow[];
  readonly busy: boolean;
  readonly onReviewGroup?: (ids: readonly number[]) => void;
}) {
  const t = en.languages;
  const [open, setOpen] = useState<{ language: string; id: number } | null>(null);
  const expanded = (id: number) => open?.language === language && open.id === id;
  // Each confidence is a column value, never a row inside the table; accepting a whole group is one
  // button above it (owner 2026-11-28).
  const groups = (['sure', 'likely'] as const).map((group) => ({ group, ids: rows.filter((row) => row.group === group && row.bulkEligible !== false).map((row) => row.id) }))
    .filter(({ ids }) => ids.length > 0);
  return <>{onReviewGroup === undefined || groups.length === 0 ? null : <div className="language-group-actions">
    {groups.map(({ group, ids }) => <Button key={group} className={group === 'sure' ? 'btn' : 'btn-2'} data-primary={group === 'sure' || undefined} busy={busy}
      onClick={() => { onReviewGroup(ids); }}>{t.reviewGroup(ids.length, group)}</Button>)}
  </div>}<Table density="compact" caption={<span className="sr-only">{t.terms}</span>}
    rows={rows} rowKey={(row) => String(row.id)}
    details={(row) => expanded(row.id) ? <>{row.candidateEvidence}<TermDetail key={language + String(row.id)} language={language} id={row.id} /></> : null}
    columns={[
      { key: 'term', header: t.columns.term, cell: (row) => <><button type="button" className="linkish" aria-expanded={expanded(row.id)} onClick={() => { setOpen(expanded(row.id) ? null : { language, id: row.id }); }}>{row.term}</button><small className="language-term-id">{row.kind}</small></> },
      { key: 'wording', header: t.columns.wording, cell: (row) => row.wording },
      { key: 'confidence', header: t.columns.confidence, cell: (row) => t.groups[row.group] },
      { key: 'evidence', header: t.columns.evidence, cell: (row) => row.evidence },
      ...(rows.some((row) => row.actions != null) ? [{ key: 'actions', header: t.columns.actions, align: 'end' as const, cell: (row: TermRow) => row.actions }] : []),
    ]} /></>;
}
