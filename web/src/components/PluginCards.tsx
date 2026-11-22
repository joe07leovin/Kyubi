// The packages that came with Kyubi as cards (picture, tags, one line, all from each package's
// card file): searchable, shown by what they connect, ticked to be installed, and each one's
// result of an install beside it. One part for the first run, Settings › Packages and the
// set-up's Sources and Outputs, so a connector looks and is chosen the same everywhere.
import { useState } from 'react';
import { en } from '../strings/en';
import { Catalogue, type CatalogueItem } from './Catalogue';

const t = en.plugins;

export type PluginGroup = 'plant' | 'business' | 'out';
export type PluginOutcome = 'waiting' | 'installed' | 'already_installed' | 'refused' | 'failed';

/** One package as its card shows it. */
export interface PluginCardData {
  readonly id: string;
  /** Its name as people say it (the card title); the id shows only in its details. */
  readonly title: string;
  readonly version: string;
  readonly group: PluginGroup;
  readonly description: string;
  readonly icon: readonly string[];
  readonly tags: readonly string[];
  readonly installed: boolean;
  /** Suggested for this box by the package's own data. */
  readonly suggested?: boolean | undefined;
}

/** One chosen package's result, with the reason when it was refused or failed. */
export interface PluginOutcomeRow { readonly id: string; readonly result: PluginOutcome; readonly reason: string | null }

export function PluginCards({ id, cards, groups, ticked, onFlip, size }: {
  /** Unique per screen: names the search field and the list. */
  readonly id: string;
  readonly cards: readonly PluginCardData[];
  /** The groups offered here. */
  readonly groups: readonly PluginGroup[];
  readonly ticked: ReadonlySet<string>;
  readonly onFlip: (id: string) => void;
  /** Rows shown at once: the screens' page size. */
  readonly size: number;
}) {
  const offered = cards.filter((c) => groups.includes(c.group));
  const [shown, setShown] = useState<string | null>(offered[0]?.id ?? null);
  const items: readonly CatalogueItem[] = offered.map((c) => ({
    id: c.id,
    title: c.title,
    line: c.description,
    icon: c.icon,
    // The package's own first tag is its category (card data); its group when it has none.
    category: c.tags[0] ?? t.groups[c.group],
    badge: c.installed ? `${c.version} · ${t.installed}` : c.version,
    // Suggested for this box by the package's own data (its suggested_for roles).
    suggested: c.suggested === true ? 0 : null,
    words: c.tags,
  }));
  return (
    <>
      <p className="caption" role="status">{t.ticked(ticked.size)}</p>
      <Catalogue
        id={id}
        label={t.list}
        items={items}
        size={size}
        selected={shown}
        chosen={ticked}
        onPick={(picked) => { setShown(picked); onFlip(picked); }}
        detail={(item) => {
          const card = offered.find((c) => c.id === item.id);
          return card === undefined ? null : (
            <div className="catalogue-card">
              <h3 className="h3">{card.title}</h3>
              <p className="caption mono">{en.catalogue.idAndVersion(card.id, item.badge ?? '')}</p>
              <p>{card.description}</p>
              {card.tags.length === 0 ? null : <p className="pkg-tags" aria-label={en.catalogue.tags}>{card.tags.map((tag) => <span key={tag}>{tag}</span>)}</p>}
              {card.installed ? null : (
                <button type="button" className={ticked.has(card.id) ? 'btn-2' : 'btn'} onClick={() => { onFlip(card.id); }}>
                  {ticked.has(card.id) ? en.catalogue.untick : en.catalogue.install}
                </button>
              )}
            </div>
          );
        }}
      />
    </>
  );
}

/** Each chosen connector's result of an install, with its reason when it was not installed. */
export function PluginResults({ results }: { readonly results: readonly PluginOutcomeRow[] }) {
  return (
    <section aria-label={t.results}>
      <h3 className="h3">{t.results}</h3>
      <ul className="install-results" aria-live="polite">
        {results.map((r) => <li key={r.id}><span>{r.id}</span> <span className="caption">{t.outcome[r.result]}{r.reason === null ? '' : `: ${r.reason}`}</span></li>)}
      </ul>
    </section>
  );
}
