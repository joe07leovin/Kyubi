// Trend: a line of averages with the min/max band, one panel per unit, a time axis and a hover
// readout. Drawn on a canvas with the screen's tokens. Every answer replaces the last: the read
// side bounds the buckets per signal, so a redraw never costs more as time goes on.
import { StrictMode, useEffect, useMemo, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import type { TrendBucket } from '../../src/api/types';
import { connect, type Data } from '../shared/guest';
import { words } from '../shared/words';
import '../shared/guest.css';
import './trend.css';
import { extent, nearest, panels, time, timeTicks, value, valueTicks, type Panel } from './chart';

const PAD = { left: 56, right: 16, top: 24, bottom: 24 };
const TICKS = 4;
const TIME_TICKS = 6;
/** Label offsets from the axis, in pixels. */
const LABEL_GAP = 8;
const LABEL_RAISE = 4;
const UNIT_LINE = 12;
const TIME_LINE = 6;
const BAND_ALPHA = 0.16;
const LINE_WIDTH = 1.5;
const OUTLINED_LINE_WIDTH = LINE_WIDTH + LINE_WIDTH;

function token(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

function draw(canvas: HTMLCanvasElement, panel: Panel, from: number, to: number, hover: number | null): void {
  const ratio = window.devicePixelRatio || 1;
  const { width, height } = canvas.getBoundingClientRect();
  canvas.width = Math.round(width * ratio);
  canvas.height = Math.round(height * ratio);
  const g = canvas.getContext('2d');
  if (g === null) { return; }
  g.scale(ratio, ratio);
  g.clearRect(0, 0, width, height);
  const range = extent(panel, true);
  if (range === null) { return; }
  const [lo, hi] = range;
  const pw = width - PAD.left - PAD.right;
  const ph = height - PAD.top - PAD.bottom;
  const x = (t: number) => PAD.left + ((t - from) / (to - from)) * pw;
  const y = (v: number) => PAD.top + (1 - (v - lo) / (hi - lo)) * ph;
  // The screen's caption type and secondary text colour (tokens the screen sent).
  g.font = token('--type-caption') || g.font;
  g.fillStyle = token('--fg-2');
  g.strokeStyle = token('--edge-2');
  g.lineWidth = 1;
  g.textAlign = 'right';
  for (const v of valueTicks(lo, hi, TICKS)) {
    g.beginPath(); g.moveTo(PAD.left, y(v)); g.lineTo(width - PAD.right, y(v)); g.stroke();
    g.fillText(value(v, null), PAD.left - LABEL_GAP, y(v) + LABEL_RAISE);
  }
  g.textAlign = 'left';
  g.fillText(panel.unit ?? '', 0, UNIT_LINE);
  g.textAlign = 'center';
  for (const t of timeTicks(from, to, TIME_TICKS)) { g.fillText(time(t, to - from), x(t), height - TIME_LINE); }
  const markEdge = token('--chart-mark-edge') || token('--fg-1');
  for (const line of panel.lines) {
    const colour = token(`--cat-${String(line.colour + 1)}`);
    // Buckets apart by more than one width are a gap: the line and band break there.
    const runs: TrendBucket[][] = [];
    for (const b of line.buckets) {
      const run = runs.at(-1);
      const previous = run?.at(-1);
      if (run !== undefined && previous !== undefined && b[0] - previous[0] <= line.width_ms) { run.push(b); } else { runs.push([b]); }
    }
    for (const run of runs) {
      g.globalAlpha = BAND_ALPHA;
      g.fillStyle = colour;
      g.beginPath();
      run.forEach((b, i) => { if (i === 0) { g.moveTo(x(b[0]), y(b[2])); } else { g.lineTo(x(b[0]), y(b[2])); } });
      [...run].reverse().forEach((b) => { g.lineTo(x(b[0]), y(b[1])); });
      g.closePath(); g.fill();
      g.globalAlpha = 1;
      g.beginPath();
      run.forEach((b, i) => { if (i === 0) { g.moveTo(x(b[0]), y(b[3])); } else { g.lineTo(x(b[0]), y(b[3])); } });
      // The neutral edge makes the line readable even where a categorical fill is below 3:1.
      g.strokeStyle = markEdge;
      g.lineWidth = OUTLINED_LINE_WIDTH;
      g.stroke();
      g.strokeStyle = colour;
      g.lineWidth = LINE_WIDTH;
      g.stroke();
    }
  }
  if (hover !== null) {
    g.strokeStyle = token('--blued');
    g.lineWidth = 1;
    g.beginPath(); g.moveTo(x(hover), PAD.top); g.lineTo(x(hover), PAD.top + ph); g.stroke();
  }
}

function PanelChart({ panel, from, to }: { readonly panel: Panel; readonly from: number; readonly to: number }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [hover, setHover] = useState<number | null>(null);
  useEffect(() => {
    const element = canvas.current;
    if (element === null) { return; }
    const redraw = () => { draw(element, panel, from, to, hover); };
    redraw();
    const observer = new ResizeObserver(redraw);
    observer.observe(element);
    return () => { observer.disconnect(); };
  }, [panel, from, to, hover]);
  const readout = hover === null ? [] : panel.lines.map((line) => ({ line, bucket: nearest(line.buckets, hover) }));
  return (
    <figure className="panel" aria-label={words.chart(panel.lines.map((l) => l.label).join(', '), time(from, to - from), time(to, to - from))}>
      <canvas
        ref={canvas}
        aria-hidden="true"
        onMouseMove={(event) => {
          const box = event.currentTarget.getBoundingClientRect();
          const share = (event.clientX - box.left - PAD.left) / (box.width - PAD.left - PAD.right);
          setHover(share < 0 || share > 1 ? null : from + share * (to - from));
        }}
        onMouseLeave={() => { setHover(null); }}
      />
      {readout.length > 0 ? (
        <figcaption className="readout">
          {readout.map(({ line, bucket }) => bucket === null ? null : (
            <div key={line.label} className="row">
              <span>{line.label}</span>
              <span>{value(bucket[3], line.unit)} <small>{words.range(value(bucket[1], null), value(bucket[2], null), time(bucket[0], to - from))}</small></span>
            </div>
          ))}
        </figcaption>
      ) : null}
    </figure>
  );
}

export function Trend() {
  const [data, setData] = useState<Data | null>(null);
  const [refused, setRefused] = useState<string | null>(null);
  useEffect(() => { connect(['time_series'], (d) => { setData(d); setRefused(null); }, setRefused); }, []);
  const shown = useMemo(() => data?.trend == null ? [] : panels(data.trend, data.signals), [data]);
  if (refused !== null) { return <p className="empty">{refused}</p>; }
  if (data === null) { return <p className="empty">{words.waiting}</p>; }
  if (data.signals.length === 0) { return <p className="empty">{words.addSignal}</p>; }
  const from = data.from_ms;
  const to = data.to_ms;
  return <div className="panels">{shown.map((panel) => <PanelChart key={panel.unit ?? ''} panel={panel} from={from} to={to} />)}</div>;
}

const root = document.getElementById('root');
if (root !== null) { createRoot(root).render(<StrictMode><Trend /></StrictMode>); }
