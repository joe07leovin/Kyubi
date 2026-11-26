import { en } from '../strings/en';
import { StatusBadge } from './StatusBadge';

export interface AgeProps {
  readonly at: number;
  /** The moment the age is measured from (the time of the answer, never a clock read in render). */
  readonly now: number;
}

/** A moment and how long ago it was: "17:06:40 · 4 s ago". */
export function Age({ at, now, ageFirst = false }: AgeProps & { readonly ageFirst?: boolean }) {
  const date = en.when(at, now);
  if (ageFirst) {
    return <span className="age age-first">
      <span>{en.age.ago(now - at)}</span>
      <time className="help truncate" dateTime={new Date(at).toISOString()} title={date}>{date}</time>
    </span>;
  }
  return (
    <span className="age">
      <time dateTime={new Date(at).toISOString()}>{date}</time>
      <span className="help">{en.age.ago(now - at)}</span>
    </span>
  );
}

/** A reading's time: its age, and marked old once it is older than the engine's stale time. */
export function Freshness({ at, now, staleAfter }: AgeProps & { readonly staleAfter: number }) {
  return (
    <span className="age">
      <Age at={at} now={now} />
      {now - at > staleAfter ? <StatusBadge tone="warn" label={en.age.stale} /> : null}
    </span>
  );
}

/** Whether a moment is older than the stale time; rows use it to choose their tone. */
export function isOld(at: number | null, now: number, staleAfter: number): boolean {
  return at !== null && now - at > staleAfter;
}
