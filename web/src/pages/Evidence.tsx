import { useState } from "react";
import type { Entry, EvidencePage, Policy } from "../types";
import { useDebounced, useResource } from "../api";
import { Details, Empty, Loading, Message, formatTime } from "../components";
export default function Evidence({
  policy,
  business = false,
}: {
  policy: Policy;
  business?: boolean;
}) {
  const [query, setQuery] = useState("");
  const [chain, setChain] = useState("raw");
  const [after, setAfter] = useState<number | null>(null);
  const [selected, setSelected] = useState<Entry>();
  const term = useDebounced(query, policy.debounce_ms);
  const { data, error, loading, reload } = useResource<EvidencePage>(
    business ? "business" : "evidence",
    { query: term, chain, after },
  );
  return (
    <>
      <div className="toolbar">
        <label className="grow">
          Filter original evidence
          <input
            type="search"
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setAfter(null);
              setSelected(undefined);
            }}
            placeholder={
              business
                ? "entity:asset or an original business identifier"
                : "device:connection kind:Reading command:request-id"
            }
          />
        </label>
        {!business && (
          <label>
            Chain
            <select
              value={chain}
              onChange={(event) => {
                setChain(event.target.value);
                setAfter(null);
                setSelected(undefined);
              }}
            >
              <option value="raw">Raw observations</option>
              <option value="mapping">Mapping history</option>
              <option value="write">Command history</option>
            </select>
          </label>
        )}
        <button onClick={reload}>Refresh evidence</button>
      </div>
      {error && <Message error>{error}</Message>}
      {loading ? (
        <Loading>Reading bounded original evidence…</Loading>
      ) : (
        data && (
          <>
            <p className="secondary">{data.qualification}</p>
            <div className={selected ? "content-grid" : ""}>
              <div>
                {!data.records.length ? (
                  <Empty
                    title={
                      data.more
                        ? "Search is still advancing through original evidence"
                        : "No matching evidence in this range"
                    }
                  >
                    {data.more
                      ? "This reader has not indexed the complete history. Continue the bounded search; it may contain matching records later. Persistent evidence indexing remains unfinished."
                      : "No records matched the selected range. This does not establish that a source has never supplied data."}
                  </Empty>
                ) : (
                  <div className="table-wrap">
                    <table>
                      <thead>
                        <tr>
                          {business && <th>Source / kind</th>}
                          <th>Recorded</th>
                          <th>
                            {business ? "Business resource" : "Kind / source"}
                          </th>
                          <th>Evidence</th>
                        </tr>
                      </thead>
                      <tbody>
                        {data.records.map((record) => (
                          <tr
                            key={record.reference}
                            aria-selected={
                              selected?.reference === record.reference
                            }
                          >
                            {business && (
                              <td>
                                {record.business?.instance ||
                                  record.business?.scope ||
                                  "Not supplied"}
                                <div className="secondary">
                                  {record.business?.entity}
                                </div>
                              </td>
                            )}
                            <td>{formatTime(record.at)}</td>
                            <td>
                              {business ? (
                                <>
                                  {record.business?.label || record.summary}
                                  <div className="secondary">
                                    {record.business?.status ||
                                      "Business status not supplied"}
                                  </div>
                                </>
                              ) : (
                                <>
                                  {record.kind}
                                  <div className="secondary">
                                    {record.source || "No source identity"}
                                  </div>
                                </>
                              )}
                            </td>
                            <td>
                              <button
                                className="link-button"
                                onClick={() => setSelected(record)}
                              >
                                {business ? record.reference : record.summary}
                              </button>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
                <div className="pagination">
                  <span className="secondary">
                    Scanned through {data.through ?? "no record"} · sampled head{" "}
                    {data.head ?? "unavailable"}
                  </span>
                  <div className="actions">
                    <button
                      disabled={after === null}
                      onClick={() => setAfter(null)}
                    >
                      Start of chain
                    </button>
                    <button
                      disabled={!data.more || data.through === null}
                      onClick={() => {
                        setAfter(data.through);
                        setSelected(undefined);
                      }}
                    >
                      {data.records.length
                        ? "Next evidence"
                        : "Continue search"}
                    </button>
                  </div>
                </div>
              </div>
              {selected && (
                <aside className="detail-panel">
                  <div className="section-title">
                    <h2>Original evidence</h2>
                    <button onClick={() => setSelected(undefined)}>
                      Close
                    </button>
                  </div>
                  <Details
                    rows={[
                      ["Reference", selected.reference],
                      ["Recorded", formatTime(selected.at)],
                      ["Kind", selected.kind],
                      ["Source", selected.source],
                      ["Original address", selected.channel],
                      ["Command", selected.command],
                      ...selected.details,
                      ["Envelope hash", selected.hash],
                    ]}
                  />
                  {selected.links.length > 0 && (
                    <>
                      <h3>Linked evidence references</h3>
                      <ul>
                        {selected.links.map((link) => (
                          <li key={link}>
                            <code>{link}</code>
                          </li>
                        ))}
                      </ul>
                      <p className="secondary">
                        Cross-chain navigation is not wired in this copy;
                        references are shown exactly, not resolved against a
                        different chain.
                      </p>
                    </>
                  )}
                </aside>
              )}
            </div>
            <details>
              <summary>Reader and search qualification</summary>
              <p className="secondary">
                {data.index} Catalogue search in Configure is separate. Missing
                evidence is not automatically corruption; gap causes are known
                only when recorded.
              </p>
            </details>
          </>
        )
      )}
    </>
  );
}
