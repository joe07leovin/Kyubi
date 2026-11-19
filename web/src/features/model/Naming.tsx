import { useAttention } from '../../app/Faults';
import { useQueryClient } from '@tanstack/react-query';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { MappingEdit, UnsureTag, UnsureView } from '../../api/types';
import { Show } from '../../app/Polled';
import { useEngine, usePoll } from '../../app/engine';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { EmptyState } from '../../components/EmptyState';
import { Pager } from '../../components/Pager';
import { Panel } from '../../components/Panel';
import type { Pages, Polled } from '../../app/engine';
import { en } from '../../strings/en';
import { change, type Outcome } from '../../app/change';

const m = en.model;

interface Ask {
  readonly edit: MappingEdit;
  readonly title: string;
}

function Correction({ tag, view, onAsk, onCancel, intent }: { readonly tag: UnsureTag; readonly view: UnsureView; readonly onAsk: (cells: Record<string, string>) => void; readonly onCancel: () => void; readonly intent: 'primary' | 'secondary' }) {
  const [cells, setCells] = useState<Record<string, string>>(() =>
    Object.fromEntries(view.columns.map((c) => [c.column, tag.guess.find((g) => g.column === c.header)?.value ?? ''])),
  );
  const form = useRef<HTMLFormElement>(null);
  useEffect(() => {
    form.current?.querySelector('input')?.focus();
  }, []);
  return (
    <form
      ref={form}
      className="correction"
      aria-label={m.correcting(tag.name)}
      onSubmit={(e) => {
        e.preventDefault();
        onAsk(Object.fromEntries(Object.entries(cells).filter(([, v]) => v.trim() !== '')));
      }}
    >
      {view.columns.map((c) => {
        const id = `cell-${tag.tag.device}-${tag.tag.address}-${c.column}`;
        return (
          <div className="field" key={c.column}>
            <label htmlFor={id}>{c.header}</label>
            <input
              id={id}
              className="input"
              value={cells[c.column] ?? ''}
              onChange={(e) => {
                const value = e.target.value;
                setCells((now) => ({ ...now, [c.column]: value }));
              }}
            />
          </div>
        );
      })}
      <div className="acts">
        <button type="submit" className={intent === 'primary' ? 'btn' : 'btn-2'}>
          {m.saveCorrection}
        </button>
        <button type="button" className="btn-2" onClick={onCancel}>
          {m.cancel}
        </button>
      </div>
    </form>
  );
}

/** A tag the check would accept: confirm it (with its look-alikes) or correct it. */
function ConfirmActions({ tag, onAsk, onCorrect, intent }: { readonly tag: UnsureTag; readonly onAsk: (a: Ask) => void; readonly onCorrect: () => void; readonly intent: 'primary' | 'secondary' }) {
  return (
    <div className="acts">
      <button
        type="button"
        className={intent === 'primary' ? 'btn' : 'btn-2'} data-primary={intent === 'primary' ? true : undefined}
        onClick={() => {
          onAsk({ edit: { edit: 'confirm', tag: tag.tag }, title: m.sureTitle(tag.name) });
        }}
      >
        {m.confirm}
      </button>
      {tag.look_alikes > 0 ? (
        <button
          type="button"
          className="btn-2"
          onClick={() => {
            onAsk({ edit: { edit: 'confirm_look_alikes', tag: tag.tag }, title: m.sureAlike(tag.name, tag.look_alikes) });
          }}
        >
          {m.confirmAlike(tag.look_alikes)}
        </button>
      ) : null}
      <button type="button" className="btn-2" onClick={onCorrect}>
        {m.correct}
      </button>
    </div>
  );
}

/** A tag the check would refuse as it stands: the only way on is to correct it. */
function CorrectActions({ onCorrect, intent }: { readonly onCorrect: () => void; readonly intent: 'primary' | 'secondary' }) {
  return (
    <div className="acts">
      <button type="button" className={intent === 'primary' ? 'btn' : 'btn-2'} data-primary={intent === 'primary' ? true : undefined} onClick={onCorrect}>
        {m.correct}
      </button>
    </div>
  );
}

function Tag({ tag, view, onAsk, intent }: { readonly tag: UnsureTag; readonly view: UnsureView; readonly onAsk: (a: Ask) => void; readonly intent: 'primary' | 'secondary' }) {
  const [correcting, setCorrecting] = useState(false);
  const correct = useCallback(() => {
    setCorrecting(true);
  }, []);
  const sure = tag.problems.length === 0;
  return (
    <li className="tag">
      <article aria-label={tag.name}>
        <h3 className="tag-name mono">{tag.name}</h3>
        <dl className="facts">
          <dt>{m.guess}</dt>
          <dd>{tag.guess.length === 0 ? m.noGuess : en.list(tag.guess.map((g) => en.cell(g.column, g.value)))}</dd>
          <dt>{m.confidence}</dt>
          <dd>{tag.confidence}</dd>
          <dt>{m.reason}</dt>
          <dd>{tag.reason}</dd>
          {sure ? null : (
            <>
              <dt className="state-warn">{m.needs}</dt>
              <dd>{en.list(tag.problems)}</dd>
            </>
          )}
        </dl>
        {correcting ? (
          <Correction intent={intent}
            tag={tag}
            view={view}
            onCancel={() => {
              setCorrecting(false);
            }}
            onAsk={(cells) => {
              onAsk({ edit: { edit: 'correct', tag: tag.tag, cells }, title: m.sureTitle(tag.name) });
            }}
          />
        ) : sure ? (
          <ConfirmActions intent={intent} tag={tag} onAsk={onAsk} onCorrect={correct} />
        ) : (
          <CorrectActions intent={intent} onCorrect={correct} />
        )}
      </article>
    </li>
  );
}

/** One card per engine-owned cohort; the browser never repeats the pattern matcher. */
function Groups({ tags, view, onAsk }: { readonly tags: readonly UnsureTag[]; readonly view: UnsureView; readonly onAsk: (a: Ask) => void }) {
  const groups = useMemo(() => {
    const grouped = new Map<string, UnsureTag[]>();
    for (const tag of tags) {
      const key = JSON.stringify(tag.cohort);
      const found = grouped.get(key);
      if (found === undefined) { grouped.set(key, [tag]); } else { found.push(tag); }
    }
    return [...grouped.values()];
  }, [tags]);
  const attention = useAttention();
  return <>{groups.map((group, position) => {
    const first = group[0];
    return first === undefined ? null : <Group key={`${first.tag.device}\u0000${first.tag.address}`} intent={position === 0 && !attention.visible ? 'primary' : 'secondary'} tags={group} view={view} onAsk={onAsk} />;
  })}</>;
}

function Group({ tags, view, onAsk, intent }: { readonly tags: readonly UnsureTag[]; readonly view: UnsureView; readonly onAsk: (a: Ask) => void; readonly intent: 'primary' | 'secondary' }) {
  const [reviewing, setReviewing] = useState(false);
  const [index, setIndex] = useState(0);
  const tag = tags[index] ?? tags[0];
  if (tag === undefined) { return null; }
  if (tags.length === 1) { return <Tag intent={intent} tag={tag} view={view} onAsk={onAsk} />; }
  return <li className="tag"><article aria-label={m.group(tag.look_alikes + 1)}>
    <h3 className="h3">{m.group(tag.look_alikes + 1)}</h3><span className="tag-name mono">{tag.name}</span>
    <p>{en.list(tag.guess.map((cell) => en.cell(cell.column, cell.value)))}</p>
    <p className="help">{tag.reason}</p>
    <p className="help">{m.groupScope(tags.length)}</p>
    <div className="acts">
      {tag.problems.length === 0 && tag.look_alikes > 0 ? <button type="button" className={intent === 'primary' && !reviewing ? 'btn' : 'btn-2'} data-primary={intent === 'primary' && !reviewing ? true : undefined} onClick={() => { onAsk({ edit: { edit: 'confirm_look_alikes', tag: tag.tag }, title: m.sureAlike(tag.name, tag.look_alikes) }); }}>{m.confirmAlike(tag.look_alikes)}</button> : null}
      <button type="button" className={intent === 'primary' && !reviewing && !(tag.problems.length === 0 && tag.look_alikes > 0) ? 'btn' : 'btn-2'} aria-expanded={reviewing} onClick={() => { setReviewing(!reviewing); }}>{m.reviewEach}</button>
    </div>
    {reviewing ? <><p>{en.pager.range(index + 1, index + 1, tags.length)}</p><ul className="plain"><Tag intent={intent} key={tag.tag.address} tag={tag} view={view} onAsk={onAsk} /></ul><button type="button" className="btn-2" disabled={index + 1 >= tags.length} onClick={() => { setIndex(index + 1); }}>{m.nextTag}</button></> : null}
  </article></li>;
}

export function Naming({ state, reload, pages }: { readonly state: Polled<UnsureView>; readonly reload: () => void; readonly pages: Pages }) {
  const { client, settings } = useEngine();
  const cache = useQueryClient();
  const [pending, setPending] = useState<{ readonly ask: Ask; readonly view: string } | null>(null);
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
          body={m.sureBody}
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
              <ul className="tag-list plain">
                <Groups tags={view.page.items} view={view} onAsk={(ask) => {
                  setOutcome(null);
                  setPending({ ask, view: view.view });
                }} />
              </ul>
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
