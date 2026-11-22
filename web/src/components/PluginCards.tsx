// The packages that came with Kyubi as cards (picture, tags, one line, all from each package's
// card file): searchable, shown by what they connect, ticked to be installed, and each one's
// result of an install beside it. One part for the first run, Settings › Packages and the
// set-up's Sources and Outputs, so a connector looks and is chosen the same everywhere.
import { useState } from 'react';
import { en } from '../strings/en';
import { AdapterCards } from './AdapterCards';
import { ChoiceCards } from './ChoiceCards';
import { TextField } from './TextField';

const t = en.plugins;

export type PluginGroup = 'plant' | 'business' | 'out';
export type PluginOutcome = 'waiting' | 'installed' | 'already_installed' | 'refused' | 'failed';

/** One package as its card shows it. */
export interface PluginCardData {
  readonly id: string;
  readonly version: string;
  readonly group: PluginGroup;
  readonly description: string;
  readonly icon: readonly string[];
  readonly tags: readonly string[];
  readonly installed: boolean;
}

/** One chosen package's result, with the reason when it was refused or failed. */
export interface PluginOutcomeRow { readonly id: string; readonly result: PluginOutcome; readonly reason: string | null }

type Shown = 'all' | PluginGroup;

export function PluginCards({ id, cards, groups, ticked, onFlip }: {
  /** Unique per screen: names the search field and the filter. */
  readonly id: string;
  readonly cards: readonly PluginCardData[];
  /** The groups offered in the filter; one group shows no filter. */
  readonly groups: readonly PluginGroup[];
  readonly ticked: ReadonlySet<string>;
  readonly onFlip: (id: string) => void;
}) {
  const [query, setQuery] = useState('');
  const [group, setGroup] = useState<Shown>('all');
  const words = query.trim().toLowerCase();
  const shown = cards.filter((c) => groups.includes(c.group) && (group === 'all' || c.group === group)
    && (words === '' || [c.id, c.description, ...c.tags].some((w) => w.toLowerCase().includes(words))));
  const choices: readonly Shown[] = ['all', ...groups];
  return (
    <>
      <TextField id={`${id}-search`} label={t.search} value={query} onChange={setQuery} />
      {groups.length > 1 ? (
        <ChoiceCards
          label={t.filter}
          name={`${id}-group`}
          selected={group}
          onSelect={(picked) => { setGroup(choices.find((g) => g === picked) ?? 'all'); }}
          choices={choices.map((g) => ({ id: g, title: t.groups[g], detail: null }))}
        />
      ) : null}
      <p className="caption" role="status">{t.ticked(ticked.size)}</p>
      {shown.length === 0 ? <p className="help">{t.none}</p> : (
        <AdapterCards
          label={t.list}
          cards={shown.map((c) => ({ id: c.id, title: c.id, version: c.installed ? `${c.version} · ${t.installed}` : c.version, description: c.description, icon: c.icon, tags: c.tags }))}
          selected={null}
          chosen={ticked}
          onPick={onFlip}
        />
      )}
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
