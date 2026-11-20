// One source, opened from its In box: how it is now, the plant side, what it feeds and its
// package; its signals one tab away. Settings and history are kept as regions for later.
import { useEngine } from '../../app/engine';
import { useSite } from '../../app/site';
import { Show } from '../../app/Polled';
import { useUrlState } from '../../app/url';
import { AdapterIcon } from '../../components/AdapterIcon';
import { Age } from '../../components/Age';
import { DetailList } from '../../components/DetailList';
import { EmptyState } from '../../components/EmptyState';
import { ScreenHeader } from '../../components/ScreenHeader';
import { StatusBadge } from '../../components/StatusBadge';
import { Unavailable } from '../../components/Unavailable';
import { ViewTabs } from '../../components/ViewTabs';
import { en } from '../../strings/en';
import { sourceEnd } from './flow';
import { Readings } from './Readings';

const t = en.source;
const tones = { flowing: 'ok', stale: 'warn', down: 'fault', off: 'none', unknown: 'none' } as const;

export function SourceScreen() {
  const { settings } = useEngine();
  const [name] = useUrlState('source');
  const [tab, setTab] = useUrlState('tab', 'health');
  const [state] = useSite();
  const source = state.kind === 'ready' ? state.data.sources.find((s) => s.source === name) ?? null : null;
  const tabs = Object.entries(t.tabs).map(([id, label]) => ({ id, label }));
  return <>
    <ScreenHeader
      title={name === '' ? en.nav.source : name}
      breadcrumb={source === null ? undefined : <span className="source-kind"><AdapterIcon />{en.list([en.site.in, source.profile?.protocol ?? en.r2.profileMissing])}</span>}
      actions={<a className="btn-2" href="#/site">{t.back}</a>}
    />
    <Show state={state}>
      {(view, at) => {
        const found = view.sources.find((s) => s.source === name);
        if (found === undefined) {
          return <EmptyState text={t.missing} />;
        }
        const end = sourceEnd(found, at, settings.stale_after_ms);
        const f = t.facts;
        const p = found.profile;
        return <>
          <ViewTabs label={t.sections} tabs={tabs} selected={tab} onSelect={setTab} />
          {tab === 'signals' ? <Readings source={found.source} /> : tab !== 'health' ? <Unavailable /> : (
            <div className="cols3">
              <section aria-labelledby="source-now">
                <h2 id="source-now" className="caption">{t.now}</h2>
                <DetailList rows={[
                  { label: f.state, value: <StatusBadge tone={tones[end.state]} label={en.site.states[end.state]} /> },
                  { label: f.last, value: found.last_received_ms === null ? en.site.never : <Age at={found.last_received_ms} now={at} /> },
                  { label: f.received, value: <span className="figure">{en.count(found.received)}</span> },
                  ...(found.down_since_ms === null ? [] : [{ label: f.downSince, value: <Age at={found.down_since_ms} now={at} /> }]),
                  ...(found.next_try_ms === null ? [] : [{ label: f.nextTry, value: <span className="figure">{en.when(found.next_try_ms, at)}</span> }]),
                ]} />
                {found.cause === null ? null : <p className="state-fault">{found.cause}</p>}
              </section>
              <section aria-labelledby="source-plant">
                <h2 id="source-plant" className="caption">{t.plant}</h2>
                <DetailList rows={[
                  { label: f.protocol, value: p?.protocol ?? en.r2.profileMissing },
                  { label: f.address, value: <span className="mono">{p?.address ?? en.r2.addressMissing}</span> },
                  { label: f.tags, value: <span className="figure">{en.count(p?.tags ?? 0)}</span> },
                  { label: f.access, value: f.readOnly },
                ]} />
              </section>
              <section aria-labelledby="source-feeds">
                <h2 id="source-feeds" className="caption">{t.feeds}</h2>
                <p className="help">{en.unavailable}</p>
                <h2 className="caption">{t.pkg}</h2>
                <DetailList rows={[
                  { label: f.adapter, value: <span className="mono">{p?.adapter ?? en.r2.profileMissing}</span> },
                  { label: f.version, value: <span className="figure">{p?.version ?? en.absent}</span> },
                  { label: f.enabled, value: p === null ? en.absent : p.enabled ? f.yes : f.no },
                ]} />
              </section>
            </div>
          )}
        </>;
      }}
    </Show>
  </>;
}
