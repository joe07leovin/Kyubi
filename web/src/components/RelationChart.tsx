import type { CurveBin } from '../api/types';

// Drawing units: the picture scales to its column; text stays the label size (CSS).
const WIDTH = 400;
const HEIGHT = 120;
const PAD = 4;
const INSET = PAD + PAD;
const LINE_STEPS = 40;
const DOT = 2.5;

/**
 * One relation, x against y: the mean of each band of x as a dot, the fitted line through them.
 * Only what was learned is drawn; the extremes of x and y are written under it as numbers.
 */
export function RelationChart({ label, bins, at, scale }: {
  readonly label: string;
  readonly bins: readonly CurveBin[];
  readonly at: (x: number) => number;
  /** The words under the line from the extremes: x lowest, y from-to, x highest. */
  readonly scale: (xLow: number, xHigh: number, yLow: number, yHigh: number) => readonly [string, string, string];
}) {
  const xs = bins.map((b) => b[0]);
  const xLow = Math.min(...xs);
  const xHigh = Math.max(...xs);
  const steps = Array.from({ length: LINE_STEPS + 1 }, (_, i) => xLow + ((xHigh - xLow) * i) / LINE_STEPS);
  const ys = [...bins.map((b) => b[1]), ...steps.map(at)];
  const yLow = Math.min(...ys);
  const yHigh = Math.max(...ys);
  const px = (v: number) => PAD + (xHigh === xLow ? 0 : ((v - xLow) / (xHigh - xLow)) * (WIDTH - INSET));
  const py = (v: number) => HEIGHT - PAD - (yHigh === yLow ? 0 : ((v - yLow) / (yHigh - yLow)) * (HEIGHT - INSET));
  return (
    <figure className="relation">
      <svg className="relation-plot" viewBox={`0 0 ${String(WIDTH)} ${String(HEIGHT)}`} role="img" aria-label={label}>
        <line className="relation-axis" x1={0} y1={HEIGHT - PAD} x2={WIDTH} y2={HEIGHT - PAD} />
        <polyline className="relation-fit" points={steps.map((v) => `${px(v).toFixed(1)},${py(at(v)).toFixed(1)}`).join(' ')} />
        {bins.map((b) => <circle key={b[0]} className="relation-bin" cx={px(b[0])} cy={py(b[1])} r={DOT} />)}
      </svg>
      <figcaption className="relation-scale">
        {scale(xLow, xHigh, yLow, yHigh).map((words) => <span key={words}>{words}</span>)}
      </figcaption>
    </figure>
  );
}
