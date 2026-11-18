import { useState } from 'react';
import type { PlantNode } from '../../api/types';
import { Show } from '../../app/Polled';
import { useEngine, usePages, usePoll } from '../../app/engine';
import { EmptyState } from '../../components/EmptyState';
import { CursorControls } from '../../components/CursorControls';
import { Panel } from '../../components/Panel';
import { Table } from '../../components/Table';
import { TreeNode } from '../../components/TreeNode';
import { Unavailable } from '../../components/Unavailable';
import { en } from '../../strings/en';

const m = en.model;
type Selection = (node: PlantNode) => void;

function Nodes({ nodes, select, selected }: { readonly nodes: readonly PlantNode[]; readonly select: Selection; readonly selected: string | undefined }) {
  return <>{nodes.map((node) => <TreeNode key={node.id}
    item={{ ...node, detail: en.list([node.level, node.class, m.childCount(node.children)].filter((value) => value !== null)) }}
    open={(parent) => <Level parent={parent} select={select} selected={selected} />}
    openLabel={m.open} closeLabel={m.close} selectLabel={m.select} selected={selected}
    onSelect={() => { select(node); }} />)}</>;
}

function Level({ parent, select, selected }: { readonly parent: string; readonly select: Selection; readonly selected: string | undefined }) {
  const { settings } = useEngine();
  const pages = usePages();
  const [state] = usePoll((client, signal) => client.plant(parent, { after: pages.after, limit: settings.page_items }, signal), `plant:${parent}:${pages.after ?? ''}`);
  return <Show state={state}>{(view) => <>
    <Nodes nodes={view.page.items} select={select} selected={selected} />
    {view.page.next === null && pages.index === 0 ? null : <li><CursorControls label={m.tree} previous={pages.index === 0 ? null : pages.previous} next={view.page.next === null ? null : () => { if (view.page.next !== null) { pages.next(view.page.next); } }} /></li>}
  </>}</Show>;
}

function Selected({ node }: { readonly node: PlantNode }) {
  const { settings } = useEngine();
  const pages = usePages();
  const [state] = usePoll((client, signal) => client.plant(node.id, { after: pages.after, limit: settings.page_items }, signal), `measures:${node.id}:${pages.after ?? ''}`);
  const c = m.measureColumns;
  return <Panel title={node.label}>
    <p className="panel-foot help">{en.list([node.level, node.class].filter((value) => value !== null))}</p>
    <p className="panel-foot help">{m.measuresMissing}</p>
    <Show state={state}>{(view) => <>
      <Table caption={m.measures} rows={view.page.items.filter((item) => item.level === null)} rowKey={(item) => item.id} columns={[
        { key: 'measure', header: c.measure, cell: (item) => item.label },
        { key: 'kind', header: c.kind, cell: (item) => item.class ?? <span className="help" title={en.unavailable}>{en.absent}</span> },
        { key: 'unit', header: c.unit, cell: () => <span className="help" title={en.unavailable}>{en.absent}</span> },
        { key: 'tag', header: c.tag, cell: () => <span className="help" title={en.unavailable}>{en.absent}</span> },
        { key: 'from', header: c.from, cell: () => <span className="help" title={en.unavailable}>{en.absent}</span> },
        { key: 'now', header: c.now, cell: () => <span className="help" title={en.unavailable}>{en.absent}</span> },
      ]} />
      {view.page.next === null && pages.index === 0 ? null : <CursorControls label={m.tree} previous={pages.index === 0 ? null : pages.previous} next={view.page.next === null ? null : () => { if (view.page.next !== null) { pages.next(view.page.next); } }} />}
    </>}</Show>
  </Panel>;
}

/** Vocabulary and depth belong to the selected schema; IDs and detail labels stay opaque. */
export function Plant() {
  const { settings } = useEngine();
  const pages = usePages();
  const [selected, setSelected] = useState<PlantNode | null>(null);
  const [state] = usePoll((client, signal) => client.plant(null, { after: pages.after, limit: settings.page_items }, signal), `plant-top:${pages.after ?? ''}`);
  return <div className="model-layout">
    <Panel title={m.tree}><Show state={state}>{(view) => <div className="panel-body">
      {view.page.items.length === 0 ? <EmptyState text={m.treeEmpty} /> : <ul className="tree"><Nodes nodes={view.page.items} select={setSelected} selected={selected?.id} /></ul>}
      {view.page.next === null && pages.index === 0 ? null : <CursorControls label={m.tree} previous={pages.index === 0 ? null : pages.previous} next={view.page.next === null ? null : () => { if (view.page.next !== null) { pages.next(view.page.next); } }} />}
      <p className="help">{m.unmapped(view.unmapped.declined, view.unmapped.not_sure, view.unmapped.not_in_mapping)}</p>
    </div>}</Show></Panel>
    <div className="column">
      {selected === null ? <Panel title={m.measures}><EmptyState text={m.selectMachine} /></Panel> : <Selected key={selected.id} node={selected} />}
      <div className="columns"><Panel title={m.relations}><Unavailable /></Panel><Panel title={m.context}><Unavailable /></Panel></div>
    </div>
  </div>;
}
