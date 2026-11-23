// FiredLanes (docs/designs/kyubi-ui-components.md): when each of a few versions would have fired
// over the same days, one lane each: a thin baseline and a tick per firing, the count beside it.
// A chart: ink only, no colour (nothing here is an alarm), times in the label for a screen reader.
import { en } from '../strings/en';

const DAY_MS = 86_400_000;
const PERCENT = 100;

export interface Lane {
  /** Beside the lane: "v2 · 3 times". */
  readonly label: string;
  /** The version, for the spoken times. */
  readonly name: string;
  /** When it would have fired, ms since the epoch. */
  readonly at: readonly number[];
}

/** `now` is the engine's clock (the caller's), so the days end where Kyubi's do. */
export function FiredLanes({ days, lanes, now }: { readonly days: number; readonly lanes: readonly Lane[]; readonly now: number }) {
  const end = Math.max(now, ...lanes.flatMap((l) => l.at));
  const start = end - days * DAY_MS;
  const x = (at: number) => `${String(Math.min(PERCENT, Math.max(0, ((at - start) / (end - start)) * PERCENT)))}%`;
  return (
    <div className="fired-lanes">
      {lanes.map((lane) => (
        <div key={lane.name} className="fired-lane">
          <span>{lane.label}</span>
          <svg role="img" aria-label={en.rules.firedAt(lane.name, lane.at.map((at) => en.at24(at, now)).join(', '))} preserveAspectRatio="none">
            <line className="base" x1="0" x2="100%" y1="50%" y2="50%" />
            {lane.at.map((at) => <line key={at} className="tick" x1={x(at)} x2={x(at)} y1="15%" y2="85%" />)}
          </svg>
        </div>
      ))}
    </div>
  );
}
