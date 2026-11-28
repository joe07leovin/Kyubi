// What one document says, read the way a person asks it: one row per thing it names (a tank,
// a pump, an instrument), what it is, what it is linked to, and its other statements folded
// under it. Nothing is dropped: every finding is in a row or in that row's details.
// Which finding is which is read from the finding itself, never from a list of kinds here:
// a kind whose value names another thing in the same document is a link; a value that is structured
// data (a name and value pair, a position) is a detail; anything else says what the thing is.
import { useState } from 'react';
import type { DocumentFindingView } from '../../api/types';
import { StatusBadge, type Tone } from '../../components/StatusBadge';
import { Table } from '../../components/Table';
import { en } from '../../strings/en';

const t = en.documents;
const SURE: Readonly<Record<string, Tone>> = { high: 'ok', medium: 'warn', low: 'none' };

export interface DocumentItem {
  readonly subject: string;
  readonly says: readonly DocumentFindingView[];
  readonly links: readonly DocumentFindingView[];
  readonly details: readonly DocumentFindingView[];
}

function structured(value: string): unknown {
  const first = value.trimStart().charAt(0);
  if (first !== '[' && first !== '{') { return undefined; }
  try { const read: unknown = JSON.parse(value); return read; } catch { return undefined; }
}

/** A detail as a name and its value where the document gave a pair, else as it was written. */
export function detailText(finding: DocumentFindingView): readonly [string, string] {
  const read = structured(finding.value);
  if (Array.isArray(read)) {
    const parts: readonly unknown[] = read;
    const [name, value, ...more] = parts;
    if (more.length === 0 && typeof name === 'string' && typeof value === 'string') { return [name, value]; }
  }
  return [t.findingKinds[finding.kind] ?? finding.kind, finding.value];
}

export function itemsOf(findings: readonly DocumentFindingView[]): readonly DocumentItem[] {
  const subjects = new Set(findings.map((finding) => finding.subject));
  // A kind that links two things here links wherever it appears, also when its other end is
  // on a part of the document not shown yet.
  const linking = new Set(findings.filter((finding) => finding.value !== finding.subject && subjects.has(finding.value)).map((finding) => finding.kind));
  const items = new Map<string, { says: DocumentFindingView[]; links: DocumentFindingView[]; details: DocumentFindingView[] }>();
  for (const finding of findings) {
    const item = items.get(finding.subject) ?? { says: [], links: [], details: [] };
    items.set(finding.subject, item);
    if (structured(finding.value) !== undefined) { item.details.push(finding); }
    else if (linking.has(finding.kind)) { item.links.push(finding); }
    else { item.says.push(finding); }
  }
  return [...items].map(([subject, item]) => ({ subject, ...item }));
}

const kindWord = (finding: DocumentFindingView) => t.findingKinds[finding.kind] ?? finding.kind;
const keyOf = (finding: DocumentFindingView) => JSON.stringify([finding.kind, finding.value, finding.page, finding.place]);

export function DocumentItems({ findings, caption }: { readonly findings: readonly DocumentFindingView[]; readonly caption: string }) {
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const items = itemsOf(findings);
  const toggle = (subject: string) => {
    const next = new Set(open);
    if (!next.delete(subject)) { next.add(subject); }
    setOpen(next);
  };
  // What the file itself wrote where the screen shows the dictionary's word for it.
  const written = (item: DocumentItem) => [
    ...item.says.filter((finding) => finding.meaning !== null).map((finding) => ({ key: keyOf(finding), name: t.items.writtenType, value: finding.value })),
    ...item.links.filter((finding) => finding.meaning !== null && finding.relation !== null).map((finding) => ({ key: keyOf(finding), name: t.items.writtenLink(finding.meaning?.label ?? '', finding.value), value: finding.relation ?? '' })),
  ];
  const sureOf = (item: DocumentItem) => [...new Set([...item.says, ...item.links, ...item.details].map((finding) => finding.sure))];
  return <Table<DocumentItem>
    density="compact"
    caption={caption}
    rows={items}
    rowKey={(item) => item.subject}
    details={(item) => open.has(item.subject) && item.details.length + written(item).length > 0 ? (
      <dl className="document-details">
        {written(item).map((line) => <div key={`written:${line.key}`}><dt>{line.name}</dt><dd>{line.value}</dd></div>)}
        {item.details.map((finding) => {
          const [name, value] = detailText(finding);
          return <div key={keyOf(finding)}><dt>{name}</dt><dd>{value}{finding.page > 0 ? <span className="help"> {t.where(finding.page, finding.place)}</span> : null}</dd></div>;
        })}
      </dl>
    ) : null}
    columns={[
      { key: 'item', header: t.items.item, cell: (item) => <><strong>{item.subject}</strong>{[...new Set(item.says.map((finding) => t.where(finding.page, finding.place)))].map((place) => <span key={place} className="help document-place">{place}</span>)}</> },
      { key: 'says', header: t.items.says, cell: (item) => item.says.length === 0 ? null : <ul className="plain">{item.says.map((finding) => <li key={keyOf(finding)}>{kindWord(finding)} {finding.meaning === null ? <><span>{finding.value}</span> <span className="help">{t.items.unknown}</span></> : <strong>{finding.meaning.label}</strong>}</li>)}</ul> },
      { key: 'links', header: t.items.links, cell: (item) => item.links.length === 0 ? null : <ul className="plain">{item.links.map((finding) => <li key={keyOf(finding)}>{finding.meaning === null ? (finding.relation ?? kindWord(finding)) : finding.meaning.label} <strong>{finding.value}</strong></li>)}</ul> },
      { key: 'details', header: t.items.details, cell: (item) => item.details.length + written(item).length === 0 ? null : <button type="button" className="linkish" aria-expanded={open.has(item.subject)} onClick={() => { toggle(item.subject); }}>{t.items.count(item.details.length + written(item).length)}</button> },
      { key: 'sure', header: t.sure, cell: (item) => <>{sureOf(item).map((sure) => <StatusBadge key={sure} tone={SURE[sure] ?? 'none'} label={t.sureWords[sure] ?? sure} />)}</> },
    ]}
  />;
}
