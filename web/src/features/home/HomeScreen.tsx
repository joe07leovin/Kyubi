import { Show } from '../../app/Polled';
import { siteFlow, siteName, outputNodeState, useSite } from '../../app/site';
import { useUrlState } from '../../app/url';
import { Panel } from '../../components/Panel';
import { ScreenHeader } from '../../components/ScreenHeader';
import { FlowMap } from '../../components/FlowMap';
import { ListDetail } from '../../components/ListDetail';
import { NumberedList } from '../../components/NumberedList';
import { DetailList } from '../../components/DetailList';
import { Table } from '../../components/Table';
import { StatusBadge } from '../../components/StatusBadge';
import { Unavailable } from '../../components/Unavailable';
import { en } from '../../strings/en';

const h = en.home, r = en.r2;
export function HomeScreen() {
  const [state] = useSite();
  const [selected, setSelected] = useUrlState('selected');
  return <Show state={state}>{(view) => {
    const o = view.overview, name = siteName(view), flow = siteFlow(view, 'sites');
    const stopped = view.sources.filter((source) => source.state === 'retrying' || source.state === 'stopped');
    const warnings = view.sources.filter((source) => source.state === 'stale' || source.state === 'unknown');
    const faults = stopped.length + o.outputs.filter((output) => outputNodeState(output) === 'stopped').length;
    const warningCount = warnings.length + o.outputs.filter((output) => outputNodeState(output) === 'warning').length;
    const output = o.outputs.find((output) => `output:${output.id}` === selected);
    const affected = output === undefined ? [...stopped.map((source) => en.list([source.source, source.cause ?? en.sources.state[source.state]])), ...o.outputs.filter((item) => outputNodeState(item) === 'stopped').map((item) => en.list([item.id, item.cause ?? r.stopped]))] : [en.list([output.id, output.cause ?? (outputNodeState(output) === 'testing' ? r.testing : output.state ?? r.notSetup)])];
    return <>
      <ScreenHeader title={name} sub={r.siteSummary(view.sources.length + view.not_shown, faults, warningCount)} />
      <ListDetail variant="overview" list={<>
        <Panel title={h.map}><FlowMap columns={flow.columns} links={flow.links} selected={selected || `site:${o.site?.id ?? o.collector}`} onSelect={setSelected}><p className="panel-foot help">{r.crossSite}</p></FlowMap></Panel>
        <Panel title={r.sites}><Table caption={r.sites} rows={[view]} rowKey={() => o.site?.id ?? o.collector} columns={[
          { key: 'site', header: r.siteColumns.site, cell: () => name }, { key: 'sources', header: r.siteColumns.sources, cell: () => en.count(view.sources.length + view.not_shown) }, { key: 'outputs', header: r.siteColumns.outputs, cell: () => en.count(o.outputs.length + o.outputs_not_shown) },
          { key: 'signatures', header: r.siteColumns.signatures, cell: () => en.unavailable }, { key: 'state', header: r.siteColumns.state, cell: () => <StatusBadge tone={faults > 0 ? 'fault' : warningCount > 0 ? 'warn' : 'ok'} label={faults > 0 ? r.flowStates.warning : warningCount > 0 ? r.late : r.healthy} /> },
        ]} /></Panel>
        <Panel title={h.signatures}><div className="panel-body"><StatusBadge tone={o.needs_naming === 0 ? 'ok' : 'warn'} label={h.unsure(o.needs_naming)} /><a href="#/model?tab=naming">{h.review}</a><Unavailable /></div></Panel>
      </>} detail={<Panel title={output?.id ?? name}><div className="panel-body"><DetailList rows={[
        { label: r.affected, value: affected.length === 0 ? r.noFault : <NumberedList items={affected} /> },
        { label: r.needs, value: <a href="#/model?tab=naming">{h.unsure(o.needs_naming)}</a> },
        { label: r.reaches, value: <><p>{en.list(o.outputs.map((item) => item.id)) || en.sources.noOutputs}</p><p className="help">{r.crossSite}</p></> },
      ]} /></div></Panel>} />
    </>;
  }}</Show>;
}
