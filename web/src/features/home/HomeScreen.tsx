import { Show } from '../../app/Polled';
import { siteFlow, siteName, outputNodeState, useSite } from '../../app/site';
import { allWorking, counts, outputLive, sourceLive } from '../../app/liveState';
import { useEngine } from '../../app/engine';
import type { DestinationView, SourceView } from '../../api/types';
import type { NodeState } from '../../components/FlowMap';
import { useAttention } from '../../app/Faults';
import { useFaultBanner } from '../../app/FaultBand';
import { useUrlState } from '../../app/url';
import { Panel } from '../../components/Panel';
import { usePanelFold } from '../../components/Preferences';
import { ScreenHeader } from '../../components/ScreenHeader';
import { FlowMap } from '../../components/FlowMap';
import { ListDetail } from '../../components/ListDetail';
import { NumberedList } from '../../components/NumberedList';
import { DetailList } from '../../components/DetailList';
import { StatusBadge } from '../../components/StatusBadge';
import { en } from '../../strings/en';

const h = en.home, r = en.r2;
/** The id this viewer's fold of the map is kept under. */
const MAP_PANEL = 'home.map';
export function HomeScreen() {
  const [state] = useSite();
  const [selected, setSelected] = useUrlState('selected');
  const { settings } = useEngine();
  const { connection } = useAttention();
  const banner = useFaultBanner();
  // The viewer may fold the map to its title row; kept per viewer (owner 2026-11-30).
  const mapFold = usePanelFold(MAP_PANEL);
  return <Show state={state}>{(view, at) => {
    const stale = settings.stale_after_ms;
    const outputNode = (output: DestinationView) => outputNodeState(output, at, stale);
    const o = view.overview, name = siteName(view), flow = siteFlow(view, 'sites', at, stale, connection ?? 'live');
    // Healthy only when every source and output delivers fresh (UX-01); not known otherwise.
    const live = counts([...view.sources.map((source) => sourceLive(source, at, stale)), ...o.outputs.map((item) => outputLive(item, at, stale))]);
    const stopped = view.sources.filter((source) => source.state === 'retrying' || source.state === 'stopped');
    const warnings = view.sources.filter((source) => source.state === 'stale' || source.state === 'unknown');
    // Held (it cannot start until its cause is fixed, and says why) is its own state and a fault
    // (design system): never "late", never a warning.
    const held = o.outputs.filter((output) => outputNode(output) === 'held');
    const down = stopped.length + o.outputs.filter((output) => outputNode(output) === 'stopped').length;
    const faults = down + held.length;
    const warningCount = warnings.length + o.outputs.filter((output) => outputNode(output) === 'warning').length;
    const output = o.outputs.find((output) => `output:${output.id}` === selected);
    const affected = output === undefined ? [...stopped.map((source) => en.r3.affected(source.source, source.cause ?? en.sources.state[source.state])), ...o.outputs.filter((item) => outputNode(item) === 'stopped').map((item) => en.r3.affected(item.id, item.cause ?? r.stopped)), ...held.map((item) => en.r3.affected(item.id, item.cause ?? r.held))] : [en.list([output.id, output.cause ?? r.flowStates[outputNode(output)]])];
    const sites = flow.columns.find((column) => column.id === 'sites')?.nodes.length ?? 0;
    return <>
      <ScreenHeader title={r.allSites} sub={r.siteSummary(sites, faults, warningCount)} actions={<a className="btn-2" href="#/setup?start=site">{en.setup.newSite}</a>} />
      {banner}
      <ListDetail variant="overview" list={<>
        <Panel title={h.map} fold={mapFold} actions={<p className="help">{en.r3.pickSite}</p>}><div className="panel-body"><FlowMap columns={flow.columns} links={flow.links} selected={selected || `site:${o.site?.id ?? o.collector}`} onSelect={setSelected}></FlowMap></div></Panel>
        {/* Naming has one place, Site › Tags; Home only says how many wait there (review 2026-11-29). */}
        {o.needs_naming === 0 ? null : <Panel title={h.signatures}><div className="panel-body"><p>{h.tagsWaiting(o.needs_naming)} <a href="#/site?tab=tags">{h.placeThem}</a></p></div></Panel>}
      </>} detail={<Panel title={output?.id ?? name} sub={output === undefined ? en.r3.siteDetail(o.site?.purpose ?? '', stopped[0]?.source ?? null, stopped[0]?.down_since_ms ?? null) : output.profile.protocol} actions={<StatusBadge tone={faults > 0 ? 'fault' : warningCount > 0 ? 'warn' : allWorking(live) ? 'ok' : 'none'} label={down > 0 ? en.r3.affectedState : held.length > 0 ? r.held : warningCount > 0 ? r.late : allWorking(live) ? r.healthy : r.notKnown} />}><div className="panel-body"><DetailList rows={[
        { label: r.affected, value: affected.length === 0 ? r.noFault : <NumberedList items={affected} /> },
        { label: r.needs, value: <div className="site-need">{view.sources.map((source) => <StatusBadge key={source.source} tone={sourceTone(source.state)} label={source.source} />)}{o.outputs.map((item) => <StatusBadge key={item.id} tone={outputTone(outputNode(item))} label={item.id} />)}</div> },
        { label: r.reaches, value: <p>{en.list(o.outputs.map((item) => item.id)) || en.sources.noOutputs}</p> },
      ]} />{/* While the fault banner shows, its action is the one primary (design system, actions). */}<a className={banner === null ? 'btn' : 'btn-2'} data-primary={banner === null ? true : undefined} href="#/site">{en.r3.openSite(name)}</a></div></Panel>} />
    </>;
  }}</Show>;
}

/** A source's or output's tone in the Needs row: the same evidence and colours as the header badge. */
const sourceTone = (state: SourceView['state']) => state === 'stopped' || state === 'retrying' ? 'fault' : state === 'up' ? 'none' : 'warn';
const outputTone = (state: NodeState) => state === 'stopped' || state === 'held' ? 'fault' : state === 'warning' ? 'warn' : 'none';
