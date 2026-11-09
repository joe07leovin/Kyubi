import type { ReactNode } from "react";
import type { Report } from "./types";
export function Message({
  children,
  error = false,
}: {
  children: ReactNode;
  error?: boolean;
}) {
  return (
    <div
      className={error ? "message error" : "message"}
      role={error ? "alert" : "status"}
    >
      {children}
    </div>
  );
}
export function Loading({
  children = "Loading workspace…",
}: {
  children?: ReactNode;
}) {
  return (
    <div className="loading" role="status">
      <span className="loading-mark" aria-hidden="true" />
      {children}
    </div>
  );
}
export function PageTitle({
  eyebrow,
  title,
  description,
  actions,
}: {
  eyebrow: string;
  title: string;
  description: string;
  actions?: ReactNode;
}) {
  return (
    <header className="page-title">
      <div>
        <p className="eyebrow">{eyebrow}</p>
        <h1>{title}</h1>
        <p className="description">{description}</p>
      </div>
      {actions && <div className="actions">{actions}</div>}
    </header>
  );
}
export function Details({ rows }: { rows: [string, ReactNode][] }) {
  return (
    <dl className="detail-list">
      {rows.map(([name, value], index) => (
        <div key={`${name}-${index}`}>
          <dt>{name}</dt>
          <dd>{value === "" || value == null ? "Not supplied" : value}</dd>
        </div>
      ))}
    </dl>
  );
}
export function ReportView({ report }: { report: Report }) {
  return (
    <section className="report">
      <h3>{report.summary}</h3>
      <Details rows={report.details} />
    </section>
  );
}
export function Empty({
  title,
  children,
  action,
}: {
  title: string;
  children: ReactNode;
  action?: ReactNode;
}) {
  return (
    <section className="empty">
      <h2>{title}</h2>
      <p>{children}</p>
      {action && <div className="actions">{action}</div>}
    </section>
  );
}
export function Chip({
  children,
  tone = "neutral",
}: {
  children: ReactNode;
  tone?: string;
}) {
  return (
    <span className="chip" data-tone={tone}>
      <span className="status-dot" aria-hidden="true" />
      {children}
    </span>
  );
}
export const formatTime = (value: number | null | undefined) =>
  value == null ? "Not recorded" : new Date(value).toLocaleString();
const numberFormat = new Intl.NumberFormat();
export const formatNumber = (value: number | null | undefined) =>
  value == null ? "Not measured" : numberFormat.format(value);
