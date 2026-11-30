import { Chip } from '../../components/Chip';
import { SourceCell } from '../../components/SourceCell';
import { Show } from '../../app/Polled';
import { siteFlow, siteName, outputNodeState, useSite } from '../../app/site';
import { allWorking, counts, outputLive, sourceLive } from '../../app/liveState';
import { useEngine } from '../../app/engine';
import type { DestinationView } from '../../api/types';
import { useUrlState } from '../../app/url';
import { Panel } from '../../components/Panel';
import { ScreenHeader } from '../../components/ScreenHeader';
import { FlowMap } from '../../components/FlowMap';
import { ListDetail } from '../../components/ListDetail';
import { NumberedList } from '../../components/NumberedList';
import { DetailList } from '../../components/DetailList';
import { Table } from '../../components/Table';
import { StatusBadge } from '../../components/StatusBadge';
import { en } from '../../strings/en';

const h = en.home, r = en.r2;
export function HomeScreen() {
  const [state] = useSite();
  const [selected, setSelected] = useUrlState('selected');
  const { settings } = useEngine();
  return <Show state={state}>{(view, at) => {
    const stale = settings.stale_after_ms;
    const outputNode = (output: DestinationView) => outputNodeState(output, at, stale);
    const o = view.overview, name = siteName(view), flow = siteFlow(view, 'sites', at, stale);
    // Healthy only when every source and output delivers fresh (UX-01); not known otherwise.
    const live = counts([...view.sources.map((source) => sourceLive(source, at, stale)), ...o.outputs.map((item) => outputLive(item, at, stale))]);
    const stopped = view.sources.filter((source) => source.state === 'retrying' || source.state === 'stopped');
    const warnings = view.sources.filter((source) => source.state === 'stale' || source.state === 'unknown');
    const faults = stopped.length + o.outputs.filter((output) => outputNode(output) === 'stopped').length;
    const warningCount = warnings.length + o.outputs.filter((output) => outputNode(output) === 'warning').length;
    // Held (it cannot start until its cause is fixed, and says why) is its own state: a warning, never "late".
    const held = o.outputs.filter((output) => outputNode(output) === 'held');
    const output = o.outputs.find((output) => `output:${output.id}` === selected);
    const affected = output === undefined ? [...stopped.map((source) => en.r3.affected(source.source, source.cause ?? en.sources.state[source.state])), ...o.outputs.filter((item) => outputNode(item) === 'stopped').map((item) => en.r3.affected(item.id, item.cause ?? r.stopped)), ...held.map((item) => en.r3.affected(item.id, item.cause ?? r.held))] : [en.list([output.id, output.cause ?? (outputNode(output) === 'held' ? r.held : outputNode(output) === 'testing' ? r.testing : output.state ?? r.notSetup)])];
    return <>
      <ScreenHeader title={r.allSites} sub={r.siteSummary(view.sources.length + view.not_shown, faults, warningCount + held.length)} actions={<a className="btn-2" href="#/setup">{en.setup.newSite}</a>} />
      <ListDetail variant="overview" list={<>
        <Panel title={h.map} actions={<p className="help">{en.r3.pickSite}</p>}><div className="panel-body"><FlowMap columns={flow.columns} links={flow.links} selected={selected || `site:${o.site?.id ?? o.collector}`} onSelect={setSelected}></FlowMap></div></Panel>
        <Panel title={r.sites}><Table caption={r.sites} rows={[view]} rowKey={() => o.site?.id ?? o.collector} columns={[
          { key: 'site', header: r.siteColumns.site, cell: () => <SourceCell name={name} detail={o.site?.purpose ?? r.siteSetup} /> }, { key: 'sources', header: r.siteColumns.sources, align: 'end', cell: () => en.r3.sourcesStopped(view.sources.length + view.not_shown, stopped.length) }, { key: 'outputs', header: r.siteColumns.outputs, align: 'end', cell: () => en.count(o.outputs.length + o.outputs_not_shown) },
        ]} /></Panel>
        <Panel title={h.signatures} actions={<a className="btn-2" href="#/decisions">{en.r3.approvals}</a>}><Table caption={h.signatures} rows={o.needs_naming === 0 ? [] : [o]} rowKey={() => o.collector} columns={[
          { key: 'site', header: en.r3.site, cell: () => <Chip>{name}</Chip> },
          { key: 'item', header: en.r3.item, cell: () => h.unsure(o.needs_naming) },
          { key: 'origin', header: en.r3.origin, cell: () => en.r3.mappingOrigin },
          { key: 'review', header: en.r3.review, cell: () => <a href="#/site?tab=tags">{en.r3.review}</a> },
        ]} /></Panel>
      </>} detail={<Panel title={output?.id ?? name} sub={output === undefined ? en.r3.siteDetail(o.site?.purpose ?? '', stopped[0]?.source ?? null, stopped[0]?.down_since_ms ?? null) : output.profile.protocol} actions={<StatusBadge tone={faults > 0 ? 'fault' : held.length + warningCount > 0 ? 'warn' : allWorking(live) ? 'ok' : 'none'} label={faults > 0 ? en.r3.affectedState : held.length > 0 ? r.held : warningCount > 0 ? r.late : allWorking(live) ? r.healthy : r.notKnown} />}><div className="panel-body"><DetailList rows={[
        { label: r.affected, value: affected.length === 0 ? r.noFault : <NumberedList items={affected} /> },
        { label: r.needs, value: <div className="site-need">{view.sources.map((source) => <StatusBadge key={source.source} tone={source.state === 'stopped' || source.state === 'retrying' ? 'fault' : source.state === 'up' ? 'none' : 'warn'} label={source.source} />)}{o.outputs.map((item) => <StatusBadge key={item.id} tone={outputNode(item) === 'stopped' ? 'fault' : outputNode(item) === 'held' ? 'warn' : 'none'} label={item.id} />)}</div> },
        { label: r.reaches, value: <p>{en.list(o.outputs.map((item) => item.id)) || en.sources.noOutputs}</p> },
      ]} /><a className="btn" data-primary href="#/site">{en.r3.openSite(name)}</a></div></Panel>} />
    </>;
  }}</Show>;
}
