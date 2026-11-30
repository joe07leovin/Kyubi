import { useUrlState } from '../../app/url';
import { ListDetail } from '../../components/ListDetail';
import { DetailList } from '../../components/DetailList';
import { Freshness } from '../../components/Age';
import { Quantity } from '../../components/Quantity';
import type { MachinesView, MachineView } from '../../api/types';
import { useSite, siteName } from '../../app/site';
import { Show } from '../../app/Polled';
import { useEngine, usePages, usePoll } from '../../app/engine';
import { EmptyState } from '../../components/EmptyState';
import { CursorControls } from '../../components/CursorControls';
import { Panel } from '../../components/Panel';
import { Upload } from '../../components/Upload';
import { Table } from '../../components/Table';
import { TextField } from '../../components/TextField';
import { Truncate } from '../../components/Truncate';
import { en } from '../../strings/en';
import { TabPanel } from '../../components/TabPanel';
import { Relationships } from './Relationships';
import { useConceptLabels } from '../../app/Concept';

const m = en.model;
function Selected({ id, open }: { readonly id: string; readonly open: (id: string) => void }) {
  const [asked, setTab] = useUrlState('machine', 'signals');
  const [machines] = usePoll((client, signal) => client.measures(id, { after: null, limit: 1 }, signal), JSON.stringify(['measures-head', id]));
  const isMachine = machines.kind === 'ready' && machines.data.machine !== null;
  const tab = asked === 'relationships' || asked === 'documents' || asked === 'history' ? asked : 'signals';
  const total = machines.kind === 'ready' ? machines.data.total : 0;
  if (!isMachine) { return <Signals id={id} />; }
  return (
    <TabPanel label={m.machineSections} tabs={[
      { id: 'signals', label: m.machineTabs.now, count: total },
      { id: 'relationships', label: m.machineTabs.relationships },
      { id: 'documents', label: m.machineTabs.documents },
      { id: 'history', label: m.machineTabs.history },
    ]} selected={tab} onSelect={setTab}>
      {tab === 'relationships' ? <Relationships machine={id} open={open} />
        : tab === 'signals' ? <Signals id={id} />
        : <EmptyState text={m.machineTabs.unavailable} />}
    </TabPanel>
  );
}

function Signals({ id }: { readonly id: string }) {
  const wordOf = useConceptLabels();
  const { client, settings } = useEngine();
  const pages = usePages('measures');
  const [state] = usePoll((client, signal) => client.measures(id, { after: pages.after, limit: settings.page_items }, signal), JSON.stringify(['measures', id, pages.after, settings.page_items]));
  const c = m.measureColumns;
  return <Show state={state}>{(view, at) => <>
    <Panel title={view.node.label} sub={view.machine === null ? undefined : en.r3.typeFrom(view.machine.kind === null ? en.r3.noType : wordOf(view.machine.kind), view.machine.place || en.r3.noPlace, view.machine.schema || en.r3.noSchema)} actions={<><Upload client={client} from={view.node.level === null ? null : `${view.node.level}:${view.node.label}`} /><a href="#/site">{en.r3.leaves}</a></>}><div className="panel-body">{view.machine === null || view.machine.requirements.length === 0 ? <p className="help">{en.r3.requirementsMissing}</p> : view.machine.requirements.map((sentence) => <p key={sentence}>{sentence}</p>)}</div><Table density="compact" caption={m.measures} rows={view.page.items} rowKey={(item) => JSON.stringify(item.tag)} columns={[
      { key: 'measure', header: c.measure, cell: (item) => wordOf(item.measure) },
      { key: 'kind', header: c.kind, cell: (item) => item.kind === null ? en.r2.noKind : wordOf(item.kind) },
      { key: 'unit', header: c.unit, cell: (item) => item.unit ?? en.r2.noUnit },
      { key: 'tag', header: c.tag, cell: (item) => <Truncate text={item.tag.address} mono /> },
      { key: 'from', header: c.from, cell: (item) => item.tag.device },
      { key: 'now', align: 'end', header: c.now, cell: (item) => <span className="stack"><Quantity value={item.reading?.value ?? null} unit={item.unit} />{item.reading?.at_ms === null || item.reading?.at_ms === undefined ? null : <Freshness at={item.reading.at_ms} now={at} staleAfter={settings.stale_after_ms} />}{item.reading?.gap?.cause == null ? null : <span className="help gap-cause">{item.reading.gap.cause}</span>}</span> },
    ]} /><CursorControls label={m.measures} previous={pages.index === 0 ? null : pages.previous} next={view.page.next === null ? null : () => { if (view.page.next !== null) { pages.next(view.page.next); } }} /></Panel>
    {view.parent === null ? null : <Panel title={m.relations}><div className="panel-body"><DetailList rows={[{ label: en.r2.partOf, value: <Truncate text={view.parent.label} /> }]} /></div></Panel>}
  </>}</Show>;
}

export async function findMachinePage(
  load: (after: string | null) => Promise<MachinesView>, after: string | null, query: string,
): Promise<MachinesView> {
  const search = query.trim().toLocaleLowerCase();
  let cursor = after;
  const visited = new Set<string>();
  for (;;) {
    const view = await load(cursor);
    if (search === '') { return view; }
    const items = view.page.items.filter((machine) =>
      [machine.node.label, machine.place, machine.kind ?? ''].some((part) => part.toLocaleLowerCase().includes(search)));
    const next = view.page.next;
    if (items.length > 0 || next === null || visited.has(next)) {
      return { ...view, page: { ...view.page, items, next: next !== null && visited.has(next) ? null : next } };
    }
    visited.add(next);
    cursor = next;
  }
}

/** The engine supplies owners and places; no browser vocabulary or signal-tree inference. */
export function Plant() {
  const { settings } = useEngine();
  const [site] = useSite();
  const pages = usePages('plant');
  const [selected, setSelected] = useUrlState('node');
  const [search, setSearch] = useUrlState('machine-search');
  const [state] = usePoll((client, signal) => findMachinePage(
    (after) => client.machines({ after, limit: settings.page_items }, signal), pages.after, search,
  ), JSON.stringify(['machines', pages.after, search]));
  const name = site.kind === 'ready' ? siteName(site.data) : en.r2.unnamedSite;
  return <ListDetail variant="list" list={<Panel title={name} sub={state.kind === 'ready' ? en.r3.machines(state.data.total, state.data.places) : en.loading}>
    <div className="panel-body">
      <TextField id="machine-search" type="search" label={en.catalogue.searchMachine} value={search}
        onChange={(value) => { pages.first(); setSearch(value); }} />
    </div>
    <Show state={state}>{(view) => <>
      {view.total === 0 ? <EmptyState text={m.treeEmpty} /> : view.page.items.length === 0 ? <EmptyState text={en.catalogue.noMachineMatches} /> : <MachineGroups machines={view.page.items} selected={selected} select={setSelected} />}
      <CursorControls label={m.tree} previous={pages.index === 0 ? null : pages.previous} next={view.page.next === null ? null : () => { if (view.page.next !== null) { pages.next(view.page.next); } }} />
    </>}</Show>
  </Panel>} detail={selected === '' ? <Panel title={m.measures}><EmptyState text={m.selectMachine} /></Panel> : <Selected key={selected} id={selected} open={setSelected} />} />;
}
function MachineGroups({ machines, selected, select }: { readonly machines: readonly MachineView[]; readonly selected: string; readonly select: (id: string) => void }) {
  const places = new Map<string, MachineView[]>();
  for (const machine of machines) { const list = places.get(machine.place); if (list === undefined) { places.set(machine.place, [machine]); } else { list.push(machine); } }
  return <ul className="machine-list">{[...places].map(([place, members]) => <li key={place}><h3 className="group-heading">{place || en.r3.noPlace}</h3><ul className="plain">{members.map((machine) => <li key={machine.node.id}><button type="button" className="machine-select" aria-current={selected === machine.node.id ? 'true' : undefined} aria-label={m.select(machine.node.label)} onClick={() => { select(machine.node.id); }}><Truncate text={machine.node.label} /><small>{m.presence[machine.presence](en.r2.measures(machine.node.measures))}</small></button></li>)}</ul></li>)}</ul>;
}
