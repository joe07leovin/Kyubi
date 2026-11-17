import { Show } from '../../app/Polled';
import { usePoll } from '../../app/engine';
import { EmptyState } from '../../components/EmptyState';
import { Panel } from '../../components/Panel';
import { StatusBadge } from '../../components/StatusBadge';
import { en } from '../../strings/en';

/** One job: is the site reading, and what needs a person. */
export function HomeScreen() {
  const [sources] = usePoll((client) => client.sources(), 'home-sources');
  const [unsure] = usePoll((client) => client.unsure({ after: null, limit: 1 }), 'home-unsure');
  return (
    <>
      <header>
        <h1 className="h1">{en.home.title}</h1>
      </header>
      <Panel title={en.home.sources} actions={<a href="#/sources">{en.home.goSources}</a>}>
        <Show state={sources}>
          {(view) =>
            view.sources.length === 0 ? (
              <EmptyState text={en.home.noSources} />
            ) : (
              <div className="panel-body">
                <StatusBadge
                  tone={view.sources.every((s) => s.state === 'up') ? 'ok' : 'fault'}
                  label={en.home.sourcesSummary(view.sources.filter((s) => s.state === 'up').length, view.sources.length)}
                />
              </div>
            )
          }
        </Show>
      </Panel>
      <Panel title={en.home.attention}>
        <Show state={unsure}>
          {(view) =>
            view.total === 0 ? (
              <EmptyState text={en.home.allSure} />
            ) : (
              <div className="panel-body">
                <StatusBadge tone="pending" label={en.home.unsure(view.total)} />
                <a href="#/model">{en.home.review}</a>
              </div>
            )
          }
        </Show>
      </Panel>
    </>
  );
}
