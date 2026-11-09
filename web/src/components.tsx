import { useEffect, useRef, type ReactNode } from "react";
import { Icon } from "./icons";
import type { Report } from "./types";
export function Message({
  children,
  error = false,
  summary,
  expanded = false,
}: {
  children: ReactNode;
  error?: boolean;
  summary?: string;
  expanded?: boolean;
}) {
  return (
    <details
      className={error ? "message error" : "message"}
      role={error ? "alert" : "status"}
      open={expanded || undefined}
    >
      <summary>
        <Icon name={error ? "alert" : "info"} />
        {summary ||
          (error ? "Action needs attention" : "Workspace information")}
        {error && <span aria-label="Failed actions">{Number(error)}</span>}
        <span className="secondary">Details</span>
      </summary>
      <div className="alert-details">{children}</div>
    </details>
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
        <h1>{title}</h1>
        <details className="page-help">
          <summary aria-label={`About ${title}`} title={`About ${title}`}>
            <Icon name="info" />
          </summary>
          <p>{description}</p>
        </details>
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

export function DetailDialog({
  title,
  children,
  close,
  canClose = true,
}: {
  title: string;
  children: ReactNode;
  close: () => void;
  canClose?: boolean;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const dialog = ref.current;
    if (dialog?.showModal) dialog.showModal();
    else dialog?.setAttribute("open", "");
    return () => dialog?.close?.();
  }, []);
  return (
    <dialog
      ref={ref}
      className="detail-dialog"
      aria-label={title}
      onCancel={(event) => {
        event.preventDefault();
        if (canClose) close();
      }}
    >
      <header className="section-title">
        <h2>{title}</h2>
        <button onClick={close} disabled={!canClose}>
          <Icon name="close" />
          Close
        </button>
      </header>
      {children}
    </dialog>
  );
}
