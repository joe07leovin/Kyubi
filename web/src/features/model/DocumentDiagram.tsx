// A kept document as a process diagram (docs/designs/drawing-engine.md). Where each item sits
// and how each pipe runs is the engine's drawing engine's decision; this only draws it: the
// item's symbol from the dictionary's pack, its name under it, and each tie as a pipe with an
// arrow where it enters. When the engine cannot draw the document, nothing is drawn.
import type { DocumentDrawingView } from '../../api/types';
import { usePoll } from '../../app/engine';
import { en } from '../../strings/en';

const t = en.documents.diagram;
// The arrow where a pipe enters, in the drawing's units.
const ARROW = 6;
const HALF_ARROW = 3;
// A name sits under the middle of its symbol.
const MIDDLE = 0.5;
// The name sits this far under its symbol, in the drawing's units.
const NAME_DROP = 16;
// The tag sits under the name, one caption line lower.
const TAG_DROP = 30;

function Diagram({ view, name }: { readonly view: DocumentDrawingView; readonly name: string }) {
  const { node_width: w, node_height: h } = view;
  return (
    <figure className="diagram">
      <svg viewBox={`0 0 ${String(view.width)} ${String(view.height)}`} width={view.width} height={view.height} role="img" aria-label={t.label(name)}>
        {view.ties.map((tie) => {
          const last = tie.points.at(-1);
          return (
            <g key={`${tie.from}\u0000${tie.to}`}>
              <polyline className="diagram-tie" points={tie.points.map(([x, y]) => `${String(x)},${String(y)}`).join(' ')} />
              {last === undefined ? null : <path className="diagram-arrow" d={`M${String(last[0])} ${String(last[1])} l-${String(ARROW)} -${String(HALF_ARROW)} l0 ${String(ARROW)} z`} />}
            </g>
          );
        })}
        {view.nodes.map((node) => (
          <g key={node.item}>
            {node.symbol === null
              ? <rect className="diagram-box" x={node.x} y={node.y} width={w} height={h} />
              : <image href={node.symbol} x={node.x} y={node.y} width={w} height={h} />}
            <text className="diagram-name" x={node.x + w * MIDDLE} y={node.y + h + NAME_DROP}>{node.name}</text>
            {node.tag === null ? null : <text className="diagram-tag" x={node.x + w * MIDDLE} y={node.y + h + TAG_DROP}>{node.tag}</text>}
          </g>
        ))}
      </svg>
      {view.left_out > 0 ? <figcaption className="help">{t.leftOut(view.left_out)}</figcaption> : null}
    </figure>
  );
}

export function DocumentDiagram({ version, name }: { readonly version: string; readonly name: string }) {
  const [state] = usePoll((client, signal) => client.documentDrawing(version, signal), `document-drawing:${version}`);
  if (state.kind !== 'ready' || state.data.nodes.length === 0) { return null; }
  return <Diagram view={state.data} name={name} />;
}
