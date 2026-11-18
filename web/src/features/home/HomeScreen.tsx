import { Show } from '../../app/Polled';
import { useEngine, usePoll } from '../../app/engine';
import { Freshness } from '../../components/Age';
import { EmptyState } from '../../components/EmptyState';
import { Panel } from '../../components/Panel';
import { ScreenHeader } from '../../components/ScreenHeader';
import { SourceFaults } from '../../components/SourceFaults';
import { StatusBadge } from '../../components/StatusBadge';
import { Unavailable } from '../../components/Unavailable';
import { en } from '../../strings/en';

const h = en.home;

/** V26's local view: fault first, site/map at left, decisions at right. */
export function HomeScreen() {
  const { settings } = useEngine();
  const [sources] = usePoll((client, signal) => client.sources(signal), 'home-sources');
  const [runtime] = usePoll((client, signal) => client.status(signal), 'home-runtime');
  const [unsure] = usePoll((client, signal) => client.unsure({ after: null, limit: 1 }, signal), 'home-unsure');
  return <>
    {sources.kind === 'ready' ? <SourceFaults view={sources.data} now={sources.at} staleAfter={settings.stale_after_ms} actions={<a href="#/sources">{h.goSources}</a>} /> : null}
    <ScreenHeader title={h.title} />
    <div className="home-layout">
      <div className="column">
        <Panel title={h.map}><div className="map-region"><Unavailable /></div></Panel>
        <Panel title={h.site} actions={<a href="#/sources">{h.goSources}</a>}>
          <section aria-label={h.sources}>
            <Show state={sources}>{(view, at) => view.sources.length === 0 ? <EmptyState text={h.noSources} /> : <div className="panel-body">
              <StatusBadge tone={view.sources.every((source) => source.state === 'up') && view.not_shown === 0 ? 'ok' : 'warn'} label={h.sourcesSummary(view.sources.filter((source) => source.state === 'up').length, view.sources.length + view.not_shown)} />
              {view.sampled_ms === null ? null : <Freshness at={view.sampled_ms} now={at} staleAfter={settings.stale_after_ms} />}
            </div>}</Show>
          </section>
          <Show state={runtime}>{(view, at) => <div className="panel-body">
            <p>{h.outputs(view.faces.length)}</p><Freshness at={view.at_ms} now={at} staleAfter={settings.stale_after_ms} />
            {view.faces.length === 0 ? <p className="help">{h.noOutputs}</p> : null}
          </div>}</Show>
        </Panel>
      </div>
      <div className="column">
        <Panel title={h.attention}>
          <Show state={unsure}>{(view) => view.total === 0 ? <EmptyState text={h.allSure} /> : <div className="panel-body">
            <StatusBadge tone="warn" label={h.unsure(view.total)} /><a href="#/model/naming">{h.review}</a>
          </div>}</Show>
          <section className="sub-region" aria-label={h.signatures}><h3 className="h3">{h.signatures}</h3><Unavailable /></section>
        </Panel>
        <Panel title={h.impact}><Unavailable /></Panel>
      </div>
    </div>
  </>;
}
