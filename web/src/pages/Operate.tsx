import type { Policy } from "../types";
import { useEffect, useState } from "react";
import { useResource } from "../api";
import {
  Chip,
  Details,
  Empty,
  Loading,
  Message,
  PageTitle,
  formatNumber,
  formatTime,
} from "../components";
type Link = { state: string; at_ms: number };
type Status = {
  freshness: string;
  freshness_max_ms: number;
  sample_age_ms: number;
  at_ms: number;
  phase: string;
  raw_head: number | null;
  sealed_values: number;
  sealed_gaps: number;
  append_failures: number;
  values_rate: { per_second: number; window_us: number } | null;
  append_us: number | null;
  decision: {
    record: string;
    active: string | null;
    candidate: string;
    outcome: string;
    reason: string;
  } | null;
  sources: {
    device: string;
    link: Link | null;
    received_values: number;
    last_received_ms: number | null;
  }[];
  faces: {
    name: string;
    link: Link | null;
    acknowledged: number | null;
    backlog_records: number | null;
    diagnostic: string | null;
  }[];
  storage: {
    at_ms: number;
    total_bytes: number | null;
    free_bytes: number | null;
    wal_segment_bytes: number | null;
    available_bytes: number | null;
    unavailable: string | null;
  } | null;
};
export default function Operate({ policy }: { policy: Policy }) {
  const { data, error, loading, reload } = useResource<Status>(
    "status",
    {},
    policy.refresh_interval_ms,
  );
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(
      () => setNow(Date.now()),
      policy.refresh_interval_ms,
    );
    return () => clearInterval(timer);
  }, [policy.refresh_interval_ms]);
  const fresh =
    data?.freshness === "Fresh" &&
    Math.max(0, now - data.at_ms) <= data.freshness_max_ms &&
    !error;
  const storage = data?.storage;
  return (
    <>
      <PageTitle
        eyebrow="OPERATE · F2"
        title="Runtime operations"
        description="Measured observations, with their age. A historical Running sample is not a live process check."
        actions={<button onClick={reload}>Refresh observations</button>}
      />
      {error && <Message error>{error}</Message>}
      {loading && !data && <Loading>Reading operational evidence…</Loading>}
      {!data && !loading ? (
        <Empty title="No operational snapshot available">
          Start or check the collector through the existing CLI. Opening this
          interface does not start collection or invent measurements.
        </Empty>
      ) : (
        data && (
          <>
            <div className="actions">
              <Chip tone={fresh ? "good" : "warning"}>
                {fresh
                  ? "Fresh sample"
                  : (data.freshness === "Fresh" ? "Stale" : data.freshness) +
                    " sample"}
              </Chip>
              <span className="secondary">
                Recorded {formatTime(data.at_ms)} · observed phase: {data.phase}
              </span>
              <span className="secondary">
                WAL head · {formatNumber(data.raw_head)}
              </span>
            </div>
            <details>
              <summary>Active revision and decision evidence</summary>
              <Details
                rows={[
                  ["Active revision", data.decision?.active || "Not supplied"],
                  [
                    "Candidate revision",
                    data.decision?.candidate || "Not supplied",
                  ],
                  [
                    "Recorded outcome",
                    data.decision?.outcome || "Not recorded",
                  ],
                  [
                    "Decision evidence",
                    data.decision?.record || "Not supplied",
                  ],
                  ["Reason", data.decision?.reason || "Not supplied"],
                ]}
              />
            </details>
            <div className="metrics">
              <section className="metric" data-domain="ingress">
                <span className="metric-label">
                  Ingress · sealed readings/s
                </span>
                <strong className="metric-value">
                  {fresh
                    ? formatNumber(data.values_rate?.per_second)
                    : "Unavailable"}
                </strong>
                <span className="secondary">
                  {fresh ? "Actual sampled window" : "No fresh measurement"}
                </span>
              </section>
              <section className="metric" data-domain="egress">
                <span className="metric-label">Egress · delivery backlog</span>
                <strong className="metric-value">
                  {fresh &&
                  data.faces.length > 0 &&
                  data.faces.every((face) => face.backlog_records !== null)
                    ? formatNumber(
                        data.faces.reduce(
                          (sum, face) => sum + (face.backlog_records || 0),
                          0,
                        ),
                      )
                    : "Unavailable"}
                </strong>
                <span className="secondary">
                  Records awaiting acknowledgement
                </span>
              </section>
              <section className="metric" data-domain="writes">
                <span className="metric-label">WAL · append failures</span>
                <strong className="metric-value">
                  {formatNumber(data.append_failures)}
                </strong>
                <span className="secondary">At the recorded sample</span>
              </section>
              <section className="metric" data-domain="reads">
                <span className="metric-label">Reads · request rate</span>
                <strong className="metric-value">Not measured</strong>
                <span className="secondary">
                  No read-request measurement supplied
                </span>
              </section>
            </div>
            <div className="section-title">
              <h2>Source connections</h2>
              <span className="secondary">Idle values can be healthy</span>
            </div>
            <div className="table-wrap">
              <table>
                <thead>
                  <tr>
                    <th>Connection</th>
                    <th>Observed link</th>
                    <th>Last received</th>
                    <th>Delivered values</th>
                  </tr>
                </thead>
                <tbody>
                  {data.sources.map((source) => (
                    <tr key={source.device}>
                      <td>{source.device}</td>
                      <td>
                        <Chip
                          tone={
                            !fresh
                              ? "warning"
                              : source.link?.state === "up"
                                ? "good"
                                : "neutral"
                          }
                        >
                          {fresh
                            ? source.link?.state || "Unknown"
                            : "Stale · " + (source.link?.state || "unknown")}
                        </Chip>
                      </td>
                      <td>{formatTime(source.last_received_ms)}</td>
                      <td>{formatNumber(source.received_values)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            <div className="section-title">
              <h2>Kokonoe publishers</h2>
            </div>
            {!data.faces.length ? (
              <p className="secondary">
                No publisher observations were supplied.
              </p>
            ) : (
              <div className="table-wrap">
                <table>
                  <thead>
                    <tr>
                      <th>Publisher</th>
                      <th>Observed link</th>
                      <th>Acknowledged WAL sequence</th>
                      <th>Lag · records</th>
                    </tr>
                  </thead>
                  <tbody>
                    {data.faces.map((face) => (
                      <tr key={face.name}>
                        <td>{face.name}</td>
                        <td>
                          {fresh
                            ? face.link?.state || "Unknown"
                            : "Stale observation"}
                        </td>
                        <td>{formatNumber(face.acknowledged)}</td>
                        <td>
                          {formatNumber(face.backlog_records)}
                          {face.diagnostic && (
                            <div className="secondary">{face.diagnostic}</div>
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
            <div className="section-title">
              <h2>Storage and durable evidence</h2>
            </div>
            <div className="form-grid">
              <section>
                <h3>Configured WAL volume</h3>
                {storage?.total_bytes && storage.free_bytes !== null ? (
                  <>
                    <progress
                      aria-label="Filesystem used bytes"
                      max={storage.total_bytes}
                      value={storage.total_bytes - storage.free_bytes}
                    />
                    <p className="secondary">
                      {formatNumber(storage.total_bytes - storage.free_bytes)} /{" "}
                      {formatNumber(storage.total_bytes)} bytes · sampled{" "}
                      {formatTime(storage.at_ms)}
                    </p>
                  </>
                ) : (
                  <p className="secondary">
                    {storage?.unavailable ||
                      "No filesystem capacity measurement available."}
                  </p>
                )}
              </section>
              <section>
                <h3>WAL share of that volume</h3>
                {storage?.total_bytes && storage.wal_segment_bytes !== null ? (
                  <>
                    <progress
                      aria-label="Logical WAL segment bytes as volume share"
                      max={storage.total_bytes}
                      value={storage.wal_segment_bytes}
                    />
                    <p className="secondary">
                      {formatNumber(storage.wal_segment_bytes)} logical segment
                      bytes. This is not allocated disk usage.
                    </p>
                  </>
                ) : (
                  <p className="secondary">
                    No measured denominator; no percentage inferred.
                  </p>
                )}
              </section>
            </div>
            <details>
              <summary>Recorded collector evidence</summary>
              <Details
                rows={[
                  ["WAL head", formatNumber(data.raw_head)],
                  ["Sealed readings", formatNumber(data.sealed_values)],
                  ["Recorded gaps", formatNumber(data.sealed_gaps)],
                  ["Append duration · μs", formatNumber(data.append_us)],
                  ["Sample timestamp", formatTime(data.at_ms)],
                ]}
              />
            </details>
          </>
        )
      )}
    </>
  );
}
