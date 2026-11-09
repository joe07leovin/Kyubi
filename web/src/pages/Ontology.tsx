import { useState } from "react";
import type { Policy } from "../types";
import { useDebounced, useResource } from "../api";
import {
  Details,
  DetailDialog,
  Empty,
  Loading,
  Message,
  PageTitle,
} from "../components";
import { Icon } from "../icons";
import geometry from "../design/graph-geometry.json";
type Node = { id: string; label: string; kind: string; description: string };
type Edge = {
  source: string;
  target: string;
  relation: string;
  origin: string;
};
export type GraphView = {
  provenance: string;
  focus: string | null;
  nodes: Node[];
  edges: Edge[];
  matches: Node[];
  limited: boolean;
  total: number;
};
export default function Ontology({ policy }: { policy: Policy }) {
  const [query, setQuery] = useState("");
  const [focus, setFocus] = useState<string>();
  const [selected, setSelected] = useState<Node>();
  const [list, setList] = useState(false);
  const [zoom, setZoom] = useState(1);
  const [neighbourPage, setNeighbourPage] = useState(0);
  const term = useDebounced(query, policy.debounce_ms);
  const { data, error, loading, reload } = useResource<GraphView>(
    "ontology_graph",
    { query: term, focus },
  );
  const root = data?.nodes.find((n) => n.id === data.focus);
  const allOthers = data?.nodes.filter((n) => n.id !== data.focus) || [];
  const others = allOthers.slice(
    neighbourPage * geometry.visibleRows,
    (neighbourPage + 1) * geometry.visibleRows,
  );
  const visibleNodes = root ? [root, ...others] : [];
  const visibleIds = new Set(visibleNodes.map((n) => n.id));
  const rawEdges =
    data?.edges.filter(
      (e) => visibleIds.has(e.source) && visibleIds.has(e.target),
    ) || [];
  const groups = new Map<string, Edge[]>();
  for (const edge of rawEdges) {
    const key = JSON.stringify([edge.source, edge.target]);
    groups.set(key, [...(groups.get(key) || []), edge]);
  }
  const visibleEdges = [...groups.values()].map((edges) => ({
    ...edges[0],
    relation: [...new Set(edges.map((e) => e.relation))].join(" / "),
    origin: [...new Set(edges.map((e) => e.origin))].join(" / "),
  }));
  const height =
    Math.max(1, others.length) * geometry.rowGap + geometry.inset * 2;
  const width =
    geometry.nodeWidth * 2 + geometry.columnGap + geometry.inset * 2;
  const point = (id: string) =>
    id === root?.id
      ? { x: geometry.inset, y: height / 2 - geometry.nodeHeight / 2 }
      : {
          x: geometry.inset + geometry.nodeWidth + geometry.columnGap,
          y:
            geometry.inset +
            others.findIndex((n) => n.id === id) * geometry.rowGap,
        };
  const choose = (id: string) => {
    setFocus(id);
    setSelected(undefined);
    setZoom(1);
    setNeighbourPage(0);
  };
  return (
    <>
      <PageTitle
        eyebrow="ONTOLOGY"
        title="Meaning and relationships"
        description="Defined relationships, with their original rule origins. Selecting a term changes the bounded neighbourhood; no name-based links are inferred."
      />
      <div className="toolbar">
        <label className="grow">
          Find a definition
          <input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        </label>
        <label>
          Focus term
          <select
            value={data?.focus || ""}
            onChange={(e) => choose(e.target.value)}
          >
            {root && !data?.matches.some((n) => n.id === root.id) && (
              <option value={root.id}>{root.label}</option>
            )}
            {data?.matches.map((n) => (
              <option key={n.id} value={n.id}>
                {n.label} · {n.kind}
              </option>
            ))}
          </select>
        </label>
        <button onClick={() => setList(!list)}>
          {list ? "Show graph" : "Relationship list"}
        </button>
        <button onClick={reload}>
          <Icon name="refresh" />
          Reload
        </button>
      </div>
      {error && <Message error>{error}</Message>}
      {loading ? (
        <Loading>Reading defined relationships…</Loading>
      ) : (
        data && (
          <>
            <div className="section-title">
              <span className="secondary">
                {data.provenance} · {visibleNodes.length} visible of{" "}
                {data.total} definitions
              </span>
              <div className="actions">
                <button
                  disabled={!neighbourPage}
                  onClick={() => setNeighbourPage(neighbourPage - 1)}
                >
                  Previous neighbours
                </button>
                <button
                  disabled={
                    (neighbourPage + 1) * geometry.visibleRows >=
                    allOthers.length
                  }
                  onClick={() => setNeighbourPage(neighbourPage + 1)}
                >
                  Next neighbours
                </button>
                <button
                  aria-label="Zoom out"
                  onClick={() =>
                    setZoom(
                      Math.max(geometry.zoomMin, zoom - geometry.zoomStep),
                    )
                  }
                >
                  <Icon name="minus" />
                </button>
                <button aria-label="Fit graph" onClick={() => setZoom(1)}>
                  <Icon name="fit" />
                </button>
                <button
                  aria-label="Zoom in"
                  onClick={() =>
                    setZoom(
                      Math.min(geometry.zoomMax, zoom + geometry.zoomStep),
                    )
                  }
                >
                  <Icon name="add" />
                </button>
              </div>
            </div>
            {data.limited && (
              <Message summary="Partial ontology neighbourhood">
                Neighbourhood exceeds the configured page budget. Select a more
                specific term; the graph is explicitly partial.
              </Message>
            )}
            {!root ? (
              <Empty title="No matching definition">
                Change the search. Only actual configured or explicitly bundled
                definitions are shown.
              </Empty>
            ) : list ? (
              <div className="table-wrap">
                <table>
                  <thead>
                    <tr>
                      <th>From</th>
                      <th>Relationship</th>
                      <th>To</th>
                      <th>Defined by</th>
                    </tr>
                  </thead>
                  <tbody>
                    {data.edges.map((edge, index) => (
                      <tr key={index}>
                        <td>
                          {data.nodes.find((n) => n.id === edge.source)?.label}
                        </td>
                        <td>{edge.relation}</td>
                        <td>
                          <button
                            className="link-button"
                            onClick={() => choose(edge.target)}
                          >
                            {
                              data.nodes.find((n) => n.id === edge.target)
                                ?.label
                            }
                          </button>
                        </td>
                        <td>{edge.origin}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            ) : (
              <div className="graph-viewport">
                <svg
                  role="group"
                  aria-label="Ontology relationship graph"
                  viewBox={`${width / 2 - width / zoom / 2} ${height / 2 - height / zoom / 2} ${width / zoom} ${height / zoom}`}
                >
                  <defs>
                    <marker
                      id="relationship-arrow"
                      viewBox="0 0 10 10"
                      refX="9"
                      refY="5"
                      markerWidth="6"
                      markerHeight="6"
                      orient="auto-start-reverse"
                    >
                      <path className="graph-arrow" d="M 0 0 L 10 5 L 0 10 z" />
                    </marker>
                  </defs>
                  {visibleEdges.map((edge, index) => {
                    const a = point(edge.source),
                      b = point(edge.target);
                    const forward = a.x < b.x;
                    const ax = a.x + (forward ? geometry.nodeWidth : 0),
                      bx = b.x + (forward ? 0 : geometry.nodeWidth);
                    const ay = a.y + geometry.nodeHeight / 2,
                      by = b.y + geometry.nodeHeight / 2;
                    return (
                      <g key={index}>
                        <path
                          className="graph-edge"
                          markerEnd="url(#relationship-arrow)"
                          d={`M${ax} ${ay} C${(ax + bx) / 2} ${ay} ${(ax + bx) / 2} ${by} ${bx} ${by}`}
                        />
                        <text
                          className="graph-label"
                          x={(ax + bx) / 2}
                          y={(ay + by) / 2 - geometry.nodeHeight / 2}
                        >
                          <title>
                            {edge.relation} · defined by {edge.origin}
                          </title>
                          {edge.relation}
                        </text>
                      </g>
                    );
                  })}
                  {visibleNodes.map((node) => {
                    const p = point(node.id);
                    return (
                      <g
                        key={node.id}
                        className="graph-node"
                        data-kind={node.kind}
                        role="button"
                        tabIndex={0}
                        aria-label={`Explore ${node.label}`}
                        aria-pressed={node.id === data.focus}
                        transform={`translate(${p.x},${p.y})`}
                        onClick={() => choose(node.id)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter" || e.key === " ") {
                            e.preventDefault();
                            choose(node.id);
                          }
                        }}
                      >
                        <title>
                          {node.label} · {node.description}
                        </title>
                        <rect
                          width={geometry.nodeWidth}
                          height={geometry.nodeHeight}
                        />
                        <text
                          x={geometry.inset / 2}
                          y={geometry.nodeHeight / 2}
                        >
                          {node.label.length > geometry.labelCharacters
                            ? node.label.slice(0, geometry.labelCharacters) +
                              "…"
                            : node.label}
                        </text>
                      </g>
                    );
                  })}
                </svg>
              </div>
            )}
            {root && (
              <div className="form-actions">
                <button onClick={() => setSelected(root)}>
                  Definition and provenance: {root.label}
                </button>
                <span className="secondary">
                  Class · ontology color / Measure · green. Arrows follow the
                  labelled relation.
                </span>
              </div>
            )}
          </>
        )
      )}
      {selected && (
        <DetailDialog
          title={selected.label}
          close={() => setSelected(undefined)}
        >
          <Details
            rows={[
              ["Meaning", selected.description],
              ["Kind", selected.kind],
              ["Definition identity", selected.id],
              ["Provenance", data?.provenance],
            ]}
          />
          <h3>Defined relationships</h3>
          <ul>
            {data?.edges
              .filter(
                (e) => e.source === selected.id || e.target === selected.id,
              )
              .map((e, i) => (
                <li key={i}>
                  {e.relation} · defined by {e.origin}
                </li>
              ))}
          </ul>
        </DetailDialog>
      )}
    </>
  );
}
