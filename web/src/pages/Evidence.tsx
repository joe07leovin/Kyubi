import { useEffect, useState } from "react";
import type { Entry, EvidencePage, Policy } from "../types";
import { useDebounced, useResource } from "../api";
import {
  Details,
  DetailDialog,
  Empty,
  Loading,
  Message,
  formatTime,
} from "../components";
import ConnectionPicker from "../ConnectionPicker";
import { Icon } from "../icons";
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
  const [source, setSource] = useState("");
  const [scope, setScope] = useState("");
  const [scopes, setScopes] = useState<string[]>([]);
  const [entity, setEntity] = useState("");
  const [status, setStatus] = useState("");
  const [paused, setPaused] = useState(false);
  const [sources, setSources] = useState<string[]>([]);
  const [entities, setEntities] = useState<string[]>([]);
  const [statuses, setStatuses] = useState<string[]>([]);
  const term = useDebounced(query, policy.debounce_ms);
  const { data, error, loading, reload } = useResource<EvidencePage>(
    business ? "business" : "evidence",
    { query: term, chain, after, source, scope, entity, status },
  );
  const reset = () => {
    setAfter(null);
    setSelected(undefined);
    setPaused(false);
  };
  useEffect(() => {
    reset();
  }, [term]);
  useEffect(() => {
    if (!data || loading) return;
    const merge = (previous: string[], next: string[] = []) =>
      [...new Set([...previous, ...next])]
        .sort()
        .slice(0, policy.selection_records);
    setSources((p) => merge(p, data.sources));
    setScopes((p) => merge(p, data.scopes));
    setEntities((p) => merge(p, data.entities));
    setStatuses((p) => merge(p, data.statuses));
  }, [data, loading, policy.selection_records]);
  useEffect(() => {
    if (
      !business ||
      paused ||
      loading ||
      !data?.more ||
      data.records.length ||
      data.through == null ||
      data.through === after
    )
      return;
    const timer = setTimeout(
      () => setAfter(data.through),
      policy.poll_interval_ms,
    );
    return () => clearTimeout(timer);
  }, [business, paused, loading, data, after, policy.poll_interval_ms]);
  return (
    <>
      {business && (
        <div className="segmented" aria-label="Business view">
          <button
            aria-pressed={chain === "raw"}
            onClick={() => {
              setChain("raw");
              setEntity("");
              setStatus("");
              reset();
            }}
          >
            Resources
          </button>
          <button
            aria-pressed={chain === "write"}
            onClick={() => {
              setChain("write");
              setEntity("");
              setStatus("");
              reset();
            }}
          >
            Requests / command history
          </button>
        </div>
      )}
      <div className="toolbar">
        {business && (
          <>
            <ConnectionPicker
              label="Business connection"
              value={source}
              change={(v) => {
                setSource(v);
                reset();
              }}
              items={sources}
              limit={policy.page_records}
              allowUnknown
            />
            {scopes.length > 1 && (
              <label>
                Dataset scope
                <select
                  value={scope}
                  onChange={(e) => {
                    setScope(e.target.value);
                    reset();
                  }}
                >
                  <option value="">All scopes</option>
                  {scopes.map((v) => (
                    <option key={v}>{v}</option>
                  ))}
                </select>
              </label>
            )}
            {chain === "raw" && (
              <>
                <label>
                  Resource kind
                  <select
                    value={entity}
                    onChange={(e) => {
                      setEntity(e.target.value);
                      reset();
                    }}
                  >
                    <option value="">All kinds</option>
                    {entities.map((v) => (
                      <option key={v}>{v}</option>
                    ))}
                  </select>
                </label>
                <label>
                  Status
                  <select
                    value={status}
                    onChange={(e) => {
                      setStatus(e.target.value);
                      reset();
                    }}
                  >
                    <option value="">All statuses</option>
                    {statuses.map((v) => (
                      <option key={v}>{v}</option>
                    ))}
                  </select>
                </label>
              </>
            )}
          </>
        )}
        <label className="grow">
          {business ? "Search records" : "Filter original evidence"}
          <input
            type="search"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              reset();
            }}
            placeholder={
              business
                ? "Identifier, name or recorded field"
                : "device:connection kind:Reading"
            }
          />
        </label>
        {!business && (
          <label>
            Chain
            <select
              value={chain}
              onChange={(e) => {
                setChain(e.target.value);
                reset();
              }}
            >
              <option value="raw">Raw observations</option>
              <option value="mapping">Mapping history</option>
              <option value="write">Command history</option>
            </select>
          </label>
        )}
        <button
          onClick={() => {
            reset();
            reload();
          }}
        >
          <Icon name="refresh" />
          Refresh
        </button>
      </div>
      {error && (
        <Message error>
          {error}
          <p>
            Check the configured log location and whether this source has
            delivered records. Reading never creates or repairs a chain.
          </p>
        </Message>
      )}
      {business && chain === "write" && (
        <p className="secondary">
          Recorded Kyubi requests and outcomes. Vendor work orders remain under
          Resources. This history does not send actions or grant write access.
        </p>
      )}
      {loading ? (
        <Loading>Reading bounded evidence…</Loading>
      ) : (
        data && (
          <>
            {!data.records.length ? (
              <Empty
                title={
                  data.more
                    ? paused
                      ? "Search paused"
                      : "Searching business history…"
                    : business
                      ? chain === "write"
                        ? "No recorded requests in this chain"
                        : "No matching business resources"
                      : "No matching evidence"
                }
              >
                {data.more
                  ? `Scanned through ${data.through ?? "start"} of sampled head ${data.head ?? "unknown"}. Each read uses the configured scan budget.`
                  : "No records matched this source and range. This is not a current vendor-state check."}
                {data.more && business && (
                  <button onClick={() => setPaused(!paused)}>
                    {paused ? "Resume search" : "Pause search"}
                  </button>
                )}
              </Empty>
            ) : (
              <div className="table-wrap">
                <table>
                  <thead>
                    <tr>
                      <th>Connection</th>
                      <th>
                        {business
                          ? chain === "write"
                            ? "Request / action"
                            : "Resource"
                          : "Kind / source"}
                      </th>
                      <th>Status / recorded</th>
                      <th>Details</th>
                    </tr>
                  </thead>
                  <tbody>
                    {data.records.map((record) => (
                      <tr key={record.reference}>
                        <td>
                          {record.business?.instance ||
                            record.details.find(([k]) => k === "Source")?.[1] ||
                            record.source ||
                            "Not recorded"}
                          {record.business && (
                            <div className="secondary">
                              {record.business.entity}
                            </div>
                          )}
                        </td>
                        <td>
                          {record.business?.label ||
                            record.command ||
                            record.summary}
                          {record.business && (
                            <div className="secondary">
                              {record.business.resource} · {record.business.id}
                            </div>
                          )}
                        </td>
                        <td>
                          {record.business?.status ||
                            (business
                              ? chain === "raw"
                                ? "Status not classified"
                                : record.summary
                              : record.kind)}
                          <div className="secondary">
                            {formatTime(record.at)}
                          </div>
                        </td>
                        <td>
                          <button
                            className="link-button"
                            onClick={() => setSelected(record)}
                          >
                            Open details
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
                {data.records.length} records in this window · through{" "}
                {data.through ?? "start"} / {data.head ?? "unknown"}
              </span>
              <div className="actions">
                <button disabled={after === null} onClick={reset}>
                  Start of chain
                </button>
                <button
                  disabled={!data.more || data.through === null}
                  onClick={() => {
                    setAfter(data.through);
                    setSelected(undefined);
                    setPaused(false);
                  }}
                >
                  Next records
                </button>
              </div>
            </div>
            <details className="page-help">
              <summary>Evidence and filter scope</summary>
              <p>
                {data.qualification} {data.index} Connection choices and
                kind/status options come from scanned records, not a complete
                source directory. Filters use exact recorded identity on the
                server. Sparse searches advance with bounded reads and can be
                paused.
              </p>
            </details>
          </>
        )
      )}
      {selected && (
        <DetailDialog
          title={
            selected.business?.label || selected.command || "Record details"
          }
          close={() => setSelected(undefined)}
        >
          <Details
            rows={[
              [
                "Connection",
                selected.business?.instance ||
                  selected.details.find(([k]) => k === "Source")?.[1] ||
                  selected.source,
              ],
              ["Resource kind", selected.business?.entity || selected.kind],
              [
                "Resource / request ID",
                selected.business?.id || selected.command,
              ],
              [
                "Status",
                selected.business?.status || "See recorded outcome below",
              ],
              ["Recorded", formatTime(selected.at)],
              ...selected.details.filter(([name]) => !technical(name)),
            ]}
          />
          <details>
            <summary>Original evidence and provenance</summary>
            <Details
              rows={[
                ["Reference", selected.reference],
                ["Envelope hash", selected.hash],
                ["Original address", selected.channel],
                ...selected.details.filter(([name]) => technical(name)),
              ]}
            />
            <ul>
              {selected.links.map((link) => (
                <li key={link}>
                  <code>{link}</code>
                </li>
              ))}
            </ul>
            <p className="secondary">
              References retain their original chains. Missing or foreign links
              are not resolved against another chain.
            </p>
          </details>
        </DetailDialog>
      )}
    </>
  );
}

function technical(name: string) {
  return /digest|hash|payload|bytes|encoding|schema version/i.test(name);
}
