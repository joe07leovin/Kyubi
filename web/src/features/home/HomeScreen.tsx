import type { SourcesView } from '../../api/types';
import { Show } from '../../app/Polled';
import { usePoll } from '../../app/engine';
import { EmptyState } from '../../components/EmptyState';
import { Panel } from '../../components/Panel';
import { ScreenHeader } from '../../components/ScreenHeader';
import { StatusBadge } from '../../components/StatusBadge';
import { en } from '../../strings/en';

const h = en.home;

/** Whether every source reads; when one does not, which one and why, without opening Sources. */
function SiteSources({ view }: { readonly view: SourcesView }) {
  if (view.sources.length === 0) {
    return <EmptyState text={h.noSources} />;
  }
  const down = view.sources.filter((s) => s.state !== 'up');
  const all = view.sources.length + view.not_shown;
  return (
    <div className="panel-body">
      <StatusBadge tone={down.length === 0 && view.not_shown === 0 ? 'ok' : 'fault'} label={h.sourcesSummary(view.sources.length - down.length, all)} />
      {down.length === 0 ? null : (
        <ul className="plain" aria-label={h.notReading}>
          {down.map((s) => (
            <li key={s.source} className="line">
              <span className="mono">{s.source}</span>
              <span>{en.sources.state[s.state]}</span>
              {s.cause === null ? null : <span className="help">{s.cause}</span>}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** One job: is the site reading, and what needs a person. */
export function HomeScreen() {
  const [sources] = usePoll((client, signal) => client.sources(signal), 'home-sources');
  const [unsure] = usePoll((client, signal) => client.unsure({ after: null, limit: 1 }, signal), 'home-unsure');
  return (
    <>
      <ScreenHeader title={h.title} />
      <Panel title={h.sources} actions={<a href="#/sources">{h.goSources}</a>}>
        <Show state={sources}>{(view) => <SiteSources view={view} />}</Show>
      </Panel>
      <Panel title={h.attention}>
        <Show state={unsure}>
          {(view) =>
            view.total === 0 ? (
              <EmptyState text={h.allSure} />
            ) : (
              <div className="panel-body">
                <StatusBadge tone="warn" label={h.unsure(view.total)} />
                <a href="#/model">{h.review}</a>
              </div>
            )
          }
        </Show>
      </Panel>
    </>
  );
}
