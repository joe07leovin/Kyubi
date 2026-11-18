import { useUrlState } from '../../app/url';
import { ListDetail } from '../../components/ListDetail';
import { DetailList } from '../../components/DetailList';
import { Freshness } from '../../components/Age';
import { Quantity } from '../../components/Quantity';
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
    item={{ ...node, detail: en.list([node.level, node.class, en.r2.measures(node.measures)].filter((value) => value !== null)) }}
    open={(parent) => <Level parent={parent} select={select} selected={selected} />}
    openLabel={m.open} closeLabel={m.close} selectLabel={m.select} selected={selected}
    onSelect={() => { select(node); }} />)}</>;
}

function Level({ parent, select, selected }: { readonly parent: string; readonly select: Selection; readonly selected: string | undefined }) {
  const { settings } = useEngine();
  const pages = usePages(`tree-${parent}`);
  const [state] = usePoll((client, signal) => client.plant(parent, { after: pages.after, limit: settings.page_items }, signal), `plant:${parent}:${pages.after ?? ''}`);
  return <Show state={state}>{(view) => <>
    <Nodes nodes={view.page.items} select={select} selected={selected} />
    {view.page.next === null && pages.index === 0 ? null : <li><CursorControls label={m.tree} previous={pages.index === 0 ? null : pages.previous} next={view.page.next === null ? null : () => { if (view.page.next !== null) { pages.next(view.page.next); } }} /></li>}
  </>}</Show>;
}

function Selected({ id }: { readonly id: string }) {
  const { settings } = useEngine();
  const pages = usePages('measures');
  const [state] = usePoll((client, signal) => client.measures(id, { after: pages.after, limit: settings.page_items }, signal), JSON.stringify(['measures', id, pages.after, settings.page_items]));
  const c = m.measureColumns;
  return <Show state={state}>{(view, at) => <>
    <Panel title={view.node.label}><Table density="compact" caption={m.measures} rows={view.page.items} rowKey={(item) => JSON.stringify(item.tag)} columns={[
      { key: 'measure', header: c.measure, cell: (item) => item.measure },
      { key: 'kind', header: c.kind, cell: (item) => item.kind ?? en.r2.noKind },
      { key: 'unit', header: c.unit, cell: (item) => item.unit ?? en.r2.noUnit },
      { key: 'tag', header: c.tag, cell: (item) => <span className="mono">{item.tag.address}</span> },
      { key: 'from', header: c.from, cell: (item) => item.tag.device },
      { key: 'now', header: c.now, cell: (item) => <span className="stack"><Quantity value={item.reading?.value ?? null} unit={item.unit} />{item.reading?.at_ms === null || item.reading?.at_ms === undefined ? null : <Freshness at={item.reading.at_ms} now={at} staleAfter={settings.stale_after_ms} />}{item.reading?.gap?.cause}</span> },
    ]} /><CursorControls label={m.measures} previous={pages.index === 0 ? null : pages.previous} next={view.page.next === null ? null : () => { if (view.page.next !== null) { pages.next(view.page.next); } }} /></Panel>
    <div className="columns"><Panel title={m.relations}><div className="panel-body"><DetailList rows={view.parent === null ? [] : [{ label: en.r2.partOf, value: view.parent.label }]} /><Unavailable /></div></Panel><Panel title={m.context}><Unavailable /></Panel></div>
  </>}</Show>;
}

/** Vocabulary and depth belong to the selected schema; IDs and detail labels stay opaque. */
export function Plant() {
  const { settings } = useEngine();
  const pages = usePages('plant');
  const [selected, setSelected] = useUrlState('node');
  const [state] = usePoll((client, signal) => client.plant(null, { after: pages.after, limit: settings.page_items }, signal), `plant-top:${pages.after ?? ''}`);
  return <ListDetail variant="list" list={
    <Panel title={m.tree}><Show state={state}>{(view) => <div className="panel-body">
      {view.page.items.length === 0 ? <EmptyState text={m.treeEmpty} /> : <ul className="tree"><Nodes nodes={view.page.items} select={(node) => { setSelected(node.id); }} selected={selected} /></ul>}
      {view.page.next === null && pages.index === 0 ? null : <CursorControls label={m.tree} previous={pages.index === 0 ? null : pages.previous} next={view.page.next === null ? null : () => { if (view.page.next !== null) { pages.next(view.page.next); } }} />}
      <p className="help">{m.unmapped(view.unmapped.declined, view.unmapped.not_sure, view.unmapped.not_in_mapping)}</p>
    </div>}</Show></Panel>
    } detail={selected === '' ? <><Panel title={m.measures}><EmptyState text={m.selectMachine} /></Panel><div className="columns"><Panel title={m.relations}><Unavailable /></Panel><Panel title={m.context}><Unavailable /></Panel></div></> : <Selected key={selected} id={selected} />}
    />;
}
