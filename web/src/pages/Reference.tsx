import { useState } from "react";
import type { Policy, ReferencePage } from "../types";
import { useResource } from "../api";
import { Details, Empty, Loading, Message } from "../components";
export default function Reference({
  kind,
  policy,
}: {
  kind: "model" | "ontology";
  policy: Policy;
}) {
  const [offset, setOffset] = useState(0);
  const [selected, setSelected] = useState<ReferencePage["entries"][number]>();
  const { data, error, loading, reload } = useResource<ReferencePage>(
    "reference",
    { kind, offset },
  );
  return (
    <>
      {error && <Message error>{error}</Message>}
      {loading ? (
        <Loading>Reading configured {kind}…</Loading>
      ) : (
        data && (
          <>
            <p className="secondary">{data.summary}</p>
            <div className="section-title">
              <h2>
                {kind === "model"
                  ? "Configured entities"
                  : "Definitions and rules"}
              </h2>
              <button onClick={reload}>Reload reference</button>
            </div>
            <div className="content-grid">
              <div className="reference-list">
                {data.entries.map((entry) => (
                  <button
                    className="reference-item"
                    key={entry.label}
                    aria-pressed={selected?.label === entry.label}
                    onClick={() => setSelected(entry)}
                  >
                    {entry.label}
                    {entry.class && (
                      <span className="field-help">Class · {entry.class}</span>
                    )}
                  </button>
                ))}
                {!data.entries.length && (
                  <Empty title="No configured reference entries">
                    No entity or definition was supplied by this workspace.
                    Kyubi has not substituted another schema.
                  </Empty>
                )}
                <div className="pagination">
                  <span className="secondary">
                    {data.total.toLocaleString()} entries
                  </span>
                  <div className="actions">
                    <button
                      disabled={!offset}
                      onClick={() => {
                        setOffset(Math.max(0, offset - policy.page_records));
                        setSelected(undefined);
                      }}
                    >
                      Previous
                    </button>
                    <button
                      disabled={offset + policy.page_records >= data.total}
                      onClick={() => {
                        setOffset(offset + policy.page_records);
                        setSelected(undefined);
                      }}
                    >
                      Next
                    </button>
                  </div>
                </div>
              </div>
              <aside className="detail-panel">
                {selected ? (
                  <>
                    <h2>{selected.label}</h2>
                    <Details
                      rows={selected.details.map((line, index) => {
                        const split = line.indexOf(":");
                        return split > 0
                          ? [line.slice(0, split), line.slice(split + 1).trim()]
                          : [`Detail ${index + 1}`, line];
                      })}
                    />
                  </>
                ) : (
                  <Empty title="Choose an entry">
                    Its fields, meaning and existing references appear here.
                    This is a reference view of the current configuration.
                  </Empty>
                )}
              </aside>
            </div>
          </>
        )
      )}
    </>
  );
}
