import type { ReactNode } from 'react';
import { ListDetail } from '../../components/ListDetail';
import { en } from '../../strings/en';
import './languages.css';

interface PackSummary {
  readonly tag: string;
  readonly use: string;
  readonly filled: number;
  readonly total: number;
}

interface Props {
  readonly packs: readonly PackSummary[];
  readonly selectedTag: string;
  readonly onSelect: (tag: string) => void;
  readonly detail: ReactNode;
}

export function LanguagesLayout({ packs, selectedTag, onSelect, detail }: Props) {
  const t = en.languages;
  return <section className="languages" aria-label={t.title}>
    <ListDetail variant="list" list={<>
      <h2>{t.title}</h2>
      <div className="language-packs">{packs.map(({ tag, use, filled, total }) => (
        <button type="button" className="language-pack" key={tag}
          aria-pressed={tag === selectedTag} onClick={() => { onSelect(tag); }}>
          <strong>{tag}</strong><span className="language-coverage">{t.coverage(filled, total)}</span>
          {use !== '' && <small>{use}</small>}
          {total > 0 && <meter min={0} max={total} value={filled} aria-label={t.acceptedTerms} />}
        </button>
      ))}</div>
    </>} detail={detail} />
  </section>;
}
