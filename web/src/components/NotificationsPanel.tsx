import type { NotificationState, Fault } from '../lib/notifications';
import { en } from '../strings/en';

const t = en.notifications;

export function NotificationsPanel({ state, now, waiting, waitingTags, earlier }: {
  readonly state: NotificationState;
  readonly now: number;
  readonly waitingTags?: number | undefined;
  readonly waiting: number | undefined;
  readonly earlier: readonly Fault[];
}) {
  return <div className="ask-body">
      <section>
        <h3 className="h3">{t.now}</h3>
        {state.kind === 'clear' ? <p>{t.clear}</p> : null}
        {state.kind === 'faults' ? <ul className="notification-list">
          {state.faults.map((fault) => <li key={fault.id}>
            <p>{fault.says ?? (fault.affectedOutputs === undefined ? t.cannotSend(fault.name, fault.reason) : t.cannotConnect(fault.name, fault.reason))}{' '}
              {fault.since === null ? null : <time dateTime={new Date(fault.since).toISOString()} title={en.when(fault.since, now)}>{t.since(en.shortWhen(fault.since))}</time>}
            </p>
            {fault.affectedOutputs === undefined || fault.affectedOutputs.length === 0 ? null : <p className="caption">{t.receivesNothing(en.list(fault.affectedOutputs), fault.affectedOutputs.length)}</p>}
            <a href={fault.action.href}>{fault.action.label}</a>
          </li>)}
          {(state.warnings ?? []).map((warning) => <li key={warning.id}><p>{warning.name}{en.r3.colon}{warning.reason}</p></li>)}
        </ul> : null}
        {state.kind === 'offline' ? <p>{en.unreachable.body}</p> : null}
        {state.kind === 'stale' ? <p>{en.r3.lastKnown}</p> : null}
      </section>
      {waiting === undefined || waiting === 0 ? null : <section>
        <h3 className="h3">{t.waiting}</h3><p>{en.shell.decisions(waiting)}</p><a href="#/decisions">{t.review}</a>
      </section>}
    {earlier.length === 0 ? null : <details>
      <summary>{t.earlier}</summary>
      <ul className="notification-list">{earlier.map((fault) => <li key={fault.id}><p>{t.description(fault.name, fault.reason)}</p><a href={fault.action.href}>{fault.action.label}</a></li>)}</ul>
    </details>}
    {waitingTags !== undefined && waitingTags > 0 ? <a href="#/site?tab=tags">{en.tags.waiting(waitingTags)}</a> : null}
  </div>;
}
