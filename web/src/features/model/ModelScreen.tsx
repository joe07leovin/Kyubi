import { useCallback, useEffect, useRef, useState } from 'react';
import type { MappingEdit, PlantNode, UnsureTag, UnsureView } from '../../api/types';
import { Show } from '../../app/Polled';
import { useEngine, usePages, usePoll } from '../../app/engine';
import { Banner } from '../../components/Banner';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { EmptyState } from '../../components/EmptyState';
import { Pager } from '../../components/Pager';
import { Panel } from '../../components/Panel';
import { ScreenHeader } from '../../components/ScreenHeader';
import { TreeNode, type TreeItem } from '../../components/TreeNode';
import { en } from '../../strings/en';
import { change, type Outcome } from './change';

const m = en.model;

function treeItem(node: PlantNode): TreeItem {
  const detail = en.list([node.level, node.class].filter((x) => x !== null));
  return { id: node.id, label: node.label, detail: detail === '' ? null : detail, children: node.children };
}

/** The nodes of one level; each opens the same part again for its children (lazily, on open). */
function PlantNodes({ nodes }: { readonly nodes: readonly PlantNode[] }) {
  return (
    <>
      {nodes.map((node) => (
        <TreeNode key={node.id} item={treeItem(node)} open={(id) => <PlantLevel parent={id} />} openLabel={m.open} closeLabel={m.close} />
      ))}
    </>
  );
}

function PlantLevel({ parent }: { readonly parent: string }) {
  const { settings } = useEngine();
  const [state] = usePoll((client, signal) => client.plant(parent, { after: null, limit: settings.page_items }, signal), `plant:${parent}`);
  return (
    <Show state={state}>
      {(view) => (
        <>
          <PlantNodes nodes={view.page.items} />
          {view.page.next === null ? null : <li className="help">{m.treeMore}</li>}
        </>
      )}
    </Show>
  );
}

function Plant() {
  const { settings } = useEngine();
  const [state] = usePoll((client, signal) => client.plant(null, { after: null, limit: settings.page_items }, signal), 'plant-top');
  return (
    <Panel title={m.tree}>
      <Show state={state}>
        {(view) => (
          <div className="panel-body">
            {view.page.items.length === 0 ? (
              <p className="help">{m.treeEmpty}</p>
            ) : (
              <ul className="tree">
                <PlantNodes nodes={view.page.items} />
                {view.page.next === null ? null : <li className="help">{m.treeMore}</li>}
              </ul>
            )}
            <p className="help">{m.unmapped(view.unmapped.declined, view.unmapped.not_sure, view.unmapped.not_in_mapping)}</p>
          </div>
        )}
      </Show>
    </Panel>
  );
}

interface Ask {
  readonly edit: MappingEdit;
  readonly title: string;
}

function Correction({ tag, view, onAsk, onCancel }: { readonly tag: UnsureTag; readonly view: UnsureView; readonly onAsk: (cells: Record<string, string>) => void; readonly onCancel: () => void }) {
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
        <button type="submit" className="btn">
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
function ConfirmActions({ tag, onAsk, onCorrect }: { readonly tag: UnsureTag; readonly onAsk: (a: Ask) => void; readonly onCorrect: () => void }) {
  return (
    <div className="acts">
      <button
        type="button"
        className="btn"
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
function CorrectActions({ onCorrect }: { readonly onCorrect: () => void }) {
  return (
    <div className="acts">
      <button type="button" className="btn" onClick={onCorrect}>
        {m.correct}
      </button>
    </div>
  );
}

function Tag({ tag, view, onAsk }: { readonly tag: UnsureTag; readonly view: UnsureView; readonly onAsk: (a: Ask) => void }) {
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
          <Correction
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
          <ConfirmActions tag={tag} onAsk={onAsk} onCorrect={correct} />
        ) : (
          <CorrectActions onCorrect={correct} />
        )}
      </article>
    </li>
  );
}

function Unsure() {
  const { client, settings } = useEngine();
  const pages = usePages();
  const [state, reload] = usePoll((c, signal) => c.unsure({ after: pages.after, limit: settings.page_items }, signal), `unsure:${pages.after ?? ''}`);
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
    void change(client, pending.view, pending.ask.edit, wait).then((result) => {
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
          <Banner tone="ok" title={m.done} />
        ) : (
          <Banner tone="fault" title={outcome.kind === 'refused' ? en.refused[outcome.code] : en.unreachable.title} />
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
                {view.page.items.map((tag) => (
                  <Tag
                    key={`${tag.tag.device}\u0000${tag.tag.address}`}
                    tag={tag}
                    view={view}
                    onAsk={(ask) => {
                      setOutcome(null);
                      setPending({ ask, view: view.view });
                    }}
                  />
                ))}
              </ul>
            </>
          );
        }}
      </Show>
    </Panel>
  );
}

function Words() {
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

/** One job: name the tags Kyubi is not sure of, and see where they land in the plant. */
export function ModelScreen() {
  return (
    <>
      <ScreenHeader title={m.title} sub={m.sub} />
      <div className="columns">
        <Unsure />
        <div className="column">
          <Plant />
          <Words />
        </div>
      </div>
    </>
  );
}
