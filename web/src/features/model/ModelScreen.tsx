import { useState } from 'react';
import type { MappingEdit, UnsureTag, UnsureView } from '../../api/types';
import { Show } from '../../app/Polled';
import { useEngine, usePoll } from '../../app/engine';
import { Banner } from '../../components/Banner';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { EmptyState } from '../../components/EmptyState';
import { Panel } from '../../components/Panel';
import { TreeNode } from '../../components/TreeNode';
import { en } from '../../strings/en';
import { change, type Outcome } from './change';

const m = en.model;

/** One level of the plant tree; each child opens the same part again. */
function PlantLevel({ parent }: { readonly parent: string | null }) {
  const { settings } = useEngine();
  const [state] = usePoll((client) => client.plant(parent, { after: null, limit: settings.page_items }), `plant:${parent ?? ''}`);
  return (
    <Show state={state}>
      {(view) => (
        <>
          {view.page.items.map((node) => (
            <TreeNode
              key={node.id}
              item={{
                id: node.id,
                label: node.label,
                detail: en.list([node.level, node.class].filter((x) => x !== null)) || null,
                children: node.children,
              }}
              open={(id) => <PlantLevel parent={id} />}
              openLabel={m.open}
              closeLabel={m.close}
            />
          ))}
        </>
      )}
    </Show>
  );
}

function Plant() {
  const { settings } = useEngine();
  const [state] = usePoll((client) => client.plant(null, { after: null, limit: settings.page_items }), 'plant-top');
  return (
    <Panel title={m.tree}>
      <Show state={state}>
        {(view) => (
          <div className="panel-body">
            {view.page.items.length === 0 ? <EmptyState text={m.treeEmpty} /> : null}
            <ul className="tree">
              <PlantLevel parent={null} />
            </ul>
            <p className="help">{m.unmapped(view.unmapped.declined, view.unmapped.not_sure, view.unmapped.not_in_mapping)}</p>
          </div>
        )}
      </Show>
    </Panel>
  );
}

interface Pending {
  readonly tag: UnsureTag;
  readonly edit: MappingEdit;
  readonly title: string;
}

function Correction({ tag, view, onAsk, onCancel }: { readonly tag: UnsureTag; readonly view: UnsureView; readonly onAsk: (cells: Record<string, string>) => void; readonly onCancel: () => void }) {
  const [cells, setCells] = useState<Record<string, string>>(() =>
    Object.fromEntries(view.columns.map((c) => [c.column, tag.guess.find((g) => g.column === c.header)?.value ?? ''])),
  );
  return (
    <form
      className="panel-body"
      aria-label={m.correcting(tag.name)}
      onSubmit={(e) => {
        e.preventDefault();
        onAsk(Object.fromEntries(Object.entries(cells).filter(([, v]) => v.trim() !== '')));
      }}
    >
      {view.columns.map((c) => (
        <div className="field" key={c.column}>
          <label htmlFor={`cell-${c.column}`}>{c.header}</label>
          <input
            id={`cell-${c.column}`}
            className="input"
            value={cells[c.column] ?? ''}
            onChange={(e) => {
              setCells({ ...cells, [c.column]: e.target.value });
            }}
          />
        </div>
      ))}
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

function Tag({ tag, view, onAsk }: { readonly tag: UnsureTag; readonly view: UnsureView; readonly onAsk: (p: Pending) => void }) {
  const [correcting, setCorrecting] = useState(false);
  const sure = tag.problems.length === 0;
  return (
    <article className="tag" aria-label={tag.name}>
      <p className="mono">{tag.name}</p>
      <dl>
        <dt>{m.guess}</dt>
        <dd>{tag.guess.length === 0 ? m.noGuess : en.list(tag.guess.map((g) => en.cell(g.column, g.value)))}</dd>
        <dt>{m.confidence}</dt>
        <dd>{tag.confidence}</dd>
        <dt>{m.reason}</dt>
        <dd>{tag.reason}</dd>
        {sure ? null : (
          <>
            <dt>{m.needs}</dt>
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
            onAsk({ tag, edit: { edit: 'correct', tag: tag.tag, cells }, title: m.sureTitle(tag.name) });
          }}
        />
      ) : (
        <div className="acts">
          <button
            type="button"
            className="btn"
            disabled={!sure}
            onClick={() => {
              onAsk({ tag, edit: { edit: 'confirm', tag: tag.tag }, title: m.sureTitle(tag.name) });
            }}
          >
            {m.confirm}
          </button>
          <button
            type="button"
            className="btn-2"
            onClick={() => {
              setCorrecting(true);
            }}
          >
            {m.correct}
          </button>
          {tag.look_alikes > 0 && sure ? (
            <button
              type="button"
              className="btn-2"
              onClick={() => {
                onAsk({ tag, edit: { edit: 'confirm_look_alikes', tag: tag.tag }, title: m.sureAlike(tag.name, tag.look_alikes) });
              }}
            >
              {m.confirmAlike(tag.look_alikes)}
            </button>
          ) : null}
        </div>
      )}
    </article>
  );
}

function Unsure() {
  const { client, settings } = useEngine();
  const [state, reload] = usePoll((c) => c.unsure({ after: null, limit: settings.page_items }), 'unsure');
  const [pending, setPending] = useState<{ readonly ask: Pending; readonly view: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const wait = () =>
    new Promise<void>((resolve) => {
      window.setTimeout(resolve, settings.refresh_ms);
    });
  return (
    <Panel title={m.unsure}>
      {outcome === null ? null : outcome.kind === 'done' ? (
        <Banner tone="ok" title={m.done} />
      ) : (
        <Banner tone="fault" title={outcome.kind === 'refused' ? en.refused[outcome.code] : en.unreachable.title} />
      )}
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
          onConfirm={() => {
            setBusy(true);
            void change(client, pending.view, pending.ask.edit, wait).then((result) => {
              setBusy(false);
              setPending(null);
              setOutcome(result);
              reload();
            });
          }}
        />
      )}
      <Show state={state}>
        {(view) =>
          view.total === 0 ? (
            <EmptyState text={m.unsureEmpty} />
          ) : (
            <div className="tag-list">
              <p className="caption">{m.unsureCount(view.page.items.length, view.total)}</p>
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
            </div>
          )
        }
      </Show>
    </Panel>
  );
}

function Words() {
  const { settings } = useEngine();
  const [state] = usePoll((client) => client.unknownWords({ after: null, limit: settings.page_items }), 'words');
  return (
    <Panel title={m.words}>
      <Show state={state}>
        {(page) =>
          page.items.length === 0 ? (
            <EmptyState text={m.wordsEmpty} />
          ) : (
            <ul className="panel-body">
              {page.items.map((w) => (
                <li key={`${w.column}\u0000${w.word}`}>
                  <span className="mono">{w.word}</span>
                  <span className="help">{m.wordIn(w.column)}</span>
                </li>
              ))}
            </ul>
          )
        }
      </Show>
    </Panel>
  );
}

export function ModelScreen() {
  return (
    <>
      <header>
        <h1 className="h1">{m.title}</h1>
        <p className="sub">{m.sub}</p>
      </header>
      <Unsure />
      <Plant />
      <Words />
    </>
  );
}
