// Install connectors that came with Kyubi, after the first run as in it: the same cards, ticked,
// one reviewed change (the set-up rights) that installs them as a job, then each one's result.
// Settings › Packages and the set-up's Sources and Outputs use this one part.
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { queryKeys } from '../api/queryKeys';
import type { PackagesView } from '../api/types';
import { useEngineChange, type Outcome } from './change';
import { useEngine, usePoll } from './engine';
import { Show } from './Polled';
import { PluginCards, PluginResults, type PluginGroup } from '../components/PluginCards';
import { en } from '../strings/en';

const t = en.plugins;

export function InstallPackages({ id, groups, onInstalled }: {
  /** Unique per screen. */
  readonly id: string;
  /** What may be installed here: Sources offers plant and business, Outputs out. */
  readonly groups: readonly PluginGroup[];
  /** After an install in which at least one connector was installed. */
  readonly onInstalled?: (() => void) | undefined;
}) {
  const [state] = usePoll((client, signal) => client.packages(signal), 'packages');
  return <Show state={state}>{(view) => <Install id={id} view={view} groups={groups} onInstalled={onInstalled} />}</Show>;
}

function Install({ id, view, groups, onInstalled }: {
  readonly id: string;
  readonly view: PackagesView;
  readonly groups: readonly PluginGroup[];
  readonly onInstalled?: (() => void) | undefined;
}) {
  const { client, settings } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const available = view.bundled.filter((b) => !b.installed && groups.includes(b.group));
  // Until a person ticks or unticks, the ones suggested for this box are ticked.
  const [picked, setPicked] = useState<ReadonlySet<string> | null>(null);
  const ticked = picked ?? new Set(available.filter((b) => b.suggested).map((b) => b.id));
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Outcome | null>(null);
  const install = available.filter((b) => ticked.has(b.id)).map((b) => b.id);
  const flip = (picked: string) => {
    const next = new Set(ticked);
    if (next.has(picked)) {
      next.delete(picked);
    } else {
      next.add(picked);
    }
    setPicked(next);
  };
  const go = () => {
    setBusy(true);
    setSaid(null);
    void engineChange(() => client.reviewPackages(view.view, install).then((review) => client.applyPackages(review))).then(async (outcome) => {
      setBusy(false);
      setSaid(outcome);
      setPicked(null);
      await cache.invalidateQueries({ queryKey: queryKeys.engine });
      if (outcome.kind === 'done') {
        onInstalled?.();
      }
    });
  };
  const results = view.last.length === 0 ? null : view.last;
  const failed = view.last.some((r) => r.result === 'refused' || r.result === 'failed');
  if (view.bundled.length === 0) {
    return <p className="help">{t.noneBundled}</p>;
  }
  return (
    <div className="install-packages">
      {available.length === 0
        ? <p className="help">{t.allInstalled}</p>
        : <PluginCards id={id} cards={available} groups={groups} ticked={ticked} onFlip={flip} size={settings.page_items} />}
      {results === null ? null : <PluginResults results={results} />}
      {failed && !busy ? <p className="field-problem" role="alert">{t.notAll}</p> : null}
      {said === null || said.kind === 'done' ? null
        : <p className="field-problem" role="alert">{said.kind === 'unreachable' ? en.unreachable.title : t.refused(said.code)}</p>}
      {available.length === 0 ? null : (
        <div className="acts">
          <button type="button" className="btn" disabled={busy || view.installing || install.length === 0} onClick={go}>{busy || view.installing ? t.installing : t.install}</button>
        </div>
      )}
    </div>
  );
}
