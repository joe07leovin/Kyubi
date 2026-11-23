import type { BannerState } from './FaultBanner';
import { DismissButton } from './DismissButton';
import { en } from '../strings/en';

const t = en.notifications;

export function NotificationsPanel({ state, now, waiting, onClose }: {
  readonly state: BannerState;
  readonly now: number;
  readonly waiting: number | undefined;
  readonly onClose: () => void;
}) {
  return <aside className="ask-panel" aria-label={t.title}>
    <header className="ask-header"><div><h2 className="h3">{t.title}</h2></div><DismissButton label={t.close} onClick={onClose} /></header>
    <div className="ask-body">
      <section>
        <h3 className="h3">{t.now}</h3>
        {state.kind === 'clear' ? <p>{t.clear}</p> : null}
        {state.kind === 'faults' ? <ul className="notification-list">
          {state.faults.map((fault) => <li key={fault.id}>
            <p>{fault.affectedOutputs === undefined ? t.cannotSend(fault.name, fault.reason) : t.cannotConnect(fault.name, fault.reason)}{' '}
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
    </div>
  </aside>;
}
