import type { ReactNode } from 'react';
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
  readonly actions?: ReactNode;
}

export function LanguageTerms({ rows, busy, onReviewGroup }: {
  readonly rows: readonly TermRow[];
  readonly busy: boolean;
  readonly onReviewGroup: (ids: readonly number[]) => void;
}) {
  const t = en.languages;
  return <Table density="compact" caption={<span className="sr-only">{t.terms}</span>}
    rows={rows} rowKey={(row) => String(row.id)}
    group={{
      of: (row) => t.groups[row.group],
      title: (label, items) => <strong>{label} {en.count(items.length)}</strong>,
      actions: (_label, items) => {
        const group = items[0]?.group;
        if (group !== 'sure' && group !== 'likely') { return null; }
        return <Button className={group === 'sure' ? 'btn' : 'btn-2'} data-primary={group === 'sure' || undefined} busy={busy}
          onClick={() => { onReviewGroup(items.map((row) => row.id)); }}>
          {t.reviewGroup(items.length, group)}
        </Button>;
      },
    }}
    columns={[
      { key: 'term', header: t.columns.term, cell: (row) => <><strong>{row.term}</strong><small className="language-term-id">{t.termId(row.kind, row.id)}</small></> },
      { key: 'wording', header: t.columns.wording, cell: (row) => row.wording },
      { key: 'evidence', header: t.columns.evidence, cell: (row) => row.evidence },
      { key: 'actions', header: t.columns.actions, align: 'end', cell: (row) => row.actions },
    ]} />;
}
