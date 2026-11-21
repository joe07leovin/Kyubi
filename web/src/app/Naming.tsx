import { useAttention } from './Faults';
import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useMemo, useRef, useState } from 'react';
import type { UnsureView } from '../api/types';
import { Show } from './Polled';
import { useEngine, usePages, usePoll } from './engine';
import { useUrlState } from './url';
import { ConfirmDialog } from '../components/ConfirmDialog';
import { EmptyState } from '../components/EmptyState';
import { NamingTable, type NamingAsk } from '../components/NamingTable';
import { Pager } from '../components/Pager';
import { Panel } from '../components/Panel';
import type { Pages, Polled } from './engine';
import { en } from '../strings/en';
import { change, type Outcome } from './change';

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
  const { client, settings, now } = useEngine();
  const attention = useAttention();
  const [evidence, setEvidence] = useUrlState('evidence');
  const [watching, watch] = useWatching();
  const cache = useQueryClient();
  const [pending, setPending] = useState<{ readonly ask: NamingAsk; readonly view: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const said = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (outcome !== null) {
      said.current?.focus();
    }
  }, [outcome]);
  const confirm = () => {
    if (pending === null) {
      return;
    }
    setBusy(true);
    const wait = () =>
      new Promise<void>((resolve) => {
        window.setTimeout(resolve, settings.refresh_ms);
      });
    const { view, ask } = pending;
    void change(client, () => client.review(view, ask.edit).then((review) => client.apply(review)), wait).then(async (result) => {
      await cache.invalidateQueries({ queryKey: ['engine'] });
      setBusy(false);
      setPending(null);
      setOutcome(result);
      // Done or refused, the list is looked at again from its first page: a stale view is
      // replaced by the current one before the next confirm.
      pages.first();
      reload();
    });
  };
  return (
    <Panel title={m.unsure}>
      <div ref={said} tabIndex={-1} className="said">
        {outcome === null ? null : outcome.kind === 'done' ? (
          <p role="status" aria-label={m.done}>{m.done}</p>
        ) : (
          <p role="alert" aria-label={outcome.kind === 'refused' ? en.refused[outcome.code] : en.unreachable.title}>{outcome.kind === 'refused' ? en.refused[outcome.code] : en.unreachable.title}</p>
        )}
      </div>
      {pending === null ? null : (
        <ConfirmDialog
          title={pending.ask.title}
          body={pending.ask.body}
          confirmLabel={busy ? m.working : m.confirm}
          cancelLabel={m.cancel}
          busy={busy}
          onCancel={() => {
            setPending(null);
          }}
          onConfirm={confirm}
        />
      )}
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
                primary={!attention.visible}
                onAsk={(ask) => {
                  setOutcome(null);
                  setPending({ ask, view: view.view });
                }}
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
