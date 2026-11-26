// Name many tags at once (the Tag names screen's first part): Sure names accepted together,
// Likely groups one click each, Unknown tags waiting to be named one at a time, biggest machine
// first. Every acceptance is one sealed change that lists exactly the tags it covered; "fix the
// past too" also corrects what outputs already received, from the time chosen.
import { useState } from 'react';
import type { NameGroup, NameGroupsView } from '../api/types';
import { useMappingChange } from './mappingChange';
import { Show } from './Polled';
import { useEngine, usePoll } from './engine';
import { useUrlState } from './url';
import { EmptyState } from '../components/EmptyState';
import { en } from '../strings/en';

const g = en.model.groups;

/** A local date and time (the input's value) as Unix milliseconds; empty or unreadable is none. */
function millis(local: string): number | null {
  if (local === '') {
    return null;
  }
  const at = new Date(local).getTime();
  return Number.isFinite(at) ? at : null;
}

function Preview({ group }: { readonly group: NameGroup }) {
  const more = group.count - group.preview.length;
  return (
    <ul className="plain">
      {group.preview.map((t) => (
        <li key={`${t.tag.device}\u0000${t.tag.address}`}>
          <span className="line"><span className="mono">{t.name}</span><span className="help">{g.becomes(t.proposed)}</span></span>
        </li>
      ))}
      {more > 0 ? <li className="help">{g.andMore(more)}</li> : null}
    </ul>
  );
}

export function NameGroups() {
  const { settings, now } = useEngine();
  const [state, reload] = usePoll((client, signal) => client.nameGroups(settings.page_items, signal), 'name_groups');
  const [evidence] = useUrlState('evidence');
  const [fixing, setFixing] = useState(false);
  const [from, setFrom] = useState('');
  const mapping = useMappingChange(reload);
  const past = fixing ? millis(from) : null;
  const future = past !== null && past > now();
  const accept = (view: NameGroupsView, group: NameGroup, label: string) => {
    mapping.ask({
      edit: {
        edit: 'confirm_group',
        key: group.key,
        count: group.count,
        digest: group.digest,
        ...(evidence === '' ? {} : { evidence }),
        ...(past === null ? {} : { fix_past_from: past }),
      },
      title: g.acceptTitle(group.count, label),
      body: g.acceptBody(group.count, past === null ? null : new Date(past).toLocaleString()),
    }, view.view);
  };
  const blocked = fixing && (past === null || future);
  return (
    <section className="name-review" aria-label={g.title}>
      <h2>{g.title}</h2>
      {mapping.parts}
      <Show state={state}>
        {(view) => {
          if (view.sure.count === 0 && view.likely.length === 0 && view.unknown_total === 0) {
            return <EmptyState text={g.none} />;
          }
          return (
            <div className="name-groups">
              {view.sure.count === 0 ? null : (
                <section aria-labelledby="names-sure">
                  <h3 id="names-sure" className="caption">{g.sure(view.sure.count)}</h3>
                  <p className="help">{g.sureSub(view.sure_at_percent)}</p>
                  <Preview group={view.sure} />
                  <button type="button" className="btn" data-primary disabled={blocked} onClick={() => { accept(view, view.sure, g.sureGroup); }}>{g.acceptAll(view.sure.count)}</button>
                </section>
              )}
              {view.likely.length === 0 ? null : (
                <section aria-labelledby="names-likely">
                  <h3 id="names-likely" className="caption">{g.likely(view.likely.length + view.likely_not_shown)}</h3>
                  <p className="help">{g.likelySub}</p>
                  <ul className="plain">
                    {view.likely.map((group) => {
                      const label = group.by === 'machine' ? g.machineOf(group.label) : group.label;
                      const shown = group.proposed === '' ? label : `${label} → ${group.proposed}`;
                      return (
                        <li key={group.key} className="group-line">
                          <span className="mono">{group.preview[0] ? g.example(group.preview[0].name, group.preview[0].proposed) : shown}</span>
                          <details><summary>{g.previewCount(group.preview.length, group.count)}</summary><Preview group={group} /></details>
                          <button type="button" className="btn-2" disabled={blocked} onClick={() => { accept(view, group, shown); }}>{g.accept(group.count)}</button>
                        </li>
                      );
                    })}
                  </ul>
                  {view.likely_not_shown === 0 ? null : <p className="help">{g.likelyMore(view.likely_not_shown)}</p>}
                </section>
              )}
              {view.unknown_total === 0 ? null : (
                <section aria-labelledby="names-unknown">
                  <h3 id="names-unknown" className="caption">{g.unknown(view.unknown_total)}</h3>
                  <p className="help">{g.unknownSub}</p>
                  <ul className="plain">
                    {view.unknown.map((t, i) => {
                      const first = i === 0 || view.unknown[i - 1]?.machine !== t.machine;
                      return (
                        <li key={`${t.tag.device}\u0000${t.tag.address}`}>
                          {first ? <p className="caption">{g.machineLine(t.machine, t.machine_tags)}</p> : null}
                          <span className="line"><span className="mono">{t.name}</span><span className="help">{t.missing !== undefined && t.missing.length > 0 ? g.needsPlacement(t.missing) : null}</span><a className="more" href={`#/site?tab=tags&show=all&q=${encodeURIComponent(t.name)}`}>{g.checkPlacement}</a></span>
                        </li>
                      );
                    })}
                  </ul>
                </section>
              )}
              <details className="fix-past"><summary>{g.historyOptions}</summary>
                <div className="acts">
                  <label className="line"><input type="checkbox" checked={fixing} onChange={(e) => { setFixing(e.target.checked); }} /><span>{g.fixPast}</span></label>
                  <input type="datetime-local" className="input" aria-label={g.fixPastFrom} disabled={!fixing} value={from} onChange={(e) => { setFrom(e.target.value); }} />
                </div>
                <p className={future ? 'field-problem' : 'help'}>{future ? g.fixPastFuture : g.fixPastHelp}</p>
              </details>
            </div>
          );
        }}
      </Show>
    </section>
  );
}
