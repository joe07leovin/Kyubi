import { useAttention } from './Faults';
import { useMemo } from 'react';
import { useMappingChange } from './mappingChange';
import type { UnsureView } from '../api/types';
import { Show } from './Polled';
import { useEngine, usePages, usePoll } from './engine';
import { useUrlState } from './url';
import { EmptyState } from '../components/EmptyState';
import { NamingTable } from '../components/NamingTable';
import { Pager } from '../components/Pager';
import { Panel } from '../components/Panel';
import type { Pages, Polled } from './engine';
import { en } from '../strings/en';

const m = en.model;
const SPLIT = '~';

export interface Unsure { readonly state: Polled<UnsureView>; readonly reload: () => void; readonly pages: Pages }

/** The one question for the tags Kyubi is not sure of; every part that shows them shares it. */
export function useUnsure(): Unsure {
  const { settings } = useEngine();
  const pages = usePages('naming');
  const [state, reload] = usePoll((client, signal) => client.unsure({ after: pages.after, limit: settings.page_items }, signal), `unsure:${pages.after ?? ''}`);
  return { state, reload, pages };
}

/** Which machines a person said they were starting, and when: kept in the address. */
function useWatching(): readonly [Readonly<Record<string, number>>, (machine: string, at: number | null) => void] {
  const [encoded, setEncoded] = useUrlState('watch');
  const watching = useMemo(() => {
    const found: Record<string, number> = {};
    for (const part of encoded === '' ? [] : encoded.split(',')) {
      const cut = part.lastIndexOf(SPLIT);
      const at = Number(part.slice(cut + 1));
      if (cut >= 0 && Number.isFinite(at)) { try { found[decodeURIComponent(part.slice(0, cut))] = at; } catch { /* a damaged address watches nothing */ } }
    }
    return found;
  }, [encoded]);
  const set = (machine: string, at: number | null) => {
    const next = { ...watching };
    if (at === null) { Reflect.deleteProperty(next, machine); } else { next[machine] = at; }
    setEncoded(Object.entries(next).map(([name, when]) => `${encodeURIComponent(name)}${SPLIT}${String(when)}`).join(','));
  };
  return [watching, set];
}

export function Naming({ state, reload, pages }: Unsure) {
  const { settings, now } = useEngine();
  const attention = useAttention();
  const [evidence, setEvidence] = useUrlState('evidence');
  const [watching, watch] = useWatching();
  // Done or refused, the list is looked at again from its first page: a stale view is replaced
  // by the current one before the next confirm.
  const mapping = useMappingChange(() => { pages.first(); reload(); });
  // One primary action per screen: while Sure names wait above, accepting them is it.
  const [groups] = usePoll((client, signal) => client.nameGroups(settings.page_items, signal), 'name_groups');
  const sureShown = groups.kind === 'ready' && groups.data.sure.count > 0;
  return (
    <Panel title={m.unsure}>
      {mapping.parts}
      <Show state={state}>
        {(view) => {
          if (view.total === 0) {
            return <EmptyState text={m.unsureEmpty} />;
          }
          const next = view.page.next;
          return (
            <>
              <Pager
                what={m.unsurePages}
                index={pages.index}
                pageItems={settings.page_items}
                shown={view.page.items.length}
                total={view.total}
                onPrevious={pages.index === 0 ? null : pages.previous}
                onNext={
                  next === null
                    ? null
                    : () => {
                        pages.next(next);
                      }
                }
              />
              <NamingTable
                view={view}
                morePages={pages.index > 0 || next !== null}
                evidence={evidence}
                onEvidence={setEvidence}
                watching={watching}
                onWatch={(machine, on) => { watch(machine, on ? now() : null); }}
                primary={!attention.visible && !sureShown}
                onAsk={(ask) => { mapping.ask(ask, view.view); }}
              />
            </>
          );
        }}
      </Show>
    </Panel>
  );
}

export function Words() {
  const { settings } = useEngine();
  const [state] = usePoll((client, signal) => client.unknownWords({ after: null, limit: settings.page_items }, signal), 'words');
  return (
    <Panel title={m.words}>
      <Show state={state}>
        {(page) =>
          page.items.length === 0 ? (
            <EmptyState text={m.wordsEmpty} />
          ) : (
            <div className="panel-body">
              <ul className="plain">
                {page.items.map((w) => (
                  <li key={`${w.column}\u0000${w.word}`} className="line">
                    <span className="mono">{w.word}</span>
                    <span className="help">{m.wordIn(w.column)}</span>
                  </li>
                ))}
              </ul>
              {page.next === null ? null : <p className="help">{m.wordsMore}</p>}
            </div>
          )
        }
      </Show>
    </Panel>
  );
}
