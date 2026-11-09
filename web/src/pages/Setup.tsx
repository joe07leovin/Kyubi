import { useRef, useState } from "react";
import type { Adapter, Draft, Report, Review, Workspace } from "../types";
import { request } from "../api";
import { Empty, Loading, Message, PageTitle, ReportView } from "../components";
export default function Setup({
  workspace,
  close,
  update,
  saved,
}: {
  workspace: Workspace;
  close: () => void;
  update: (value: Workspace) => void;
  saved?: (value: Workspace, message: string, source: string | null) => void;
}) {
  const [adapter, setAdapter] = useState<Adapter>();
  const [values, setValues] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [report, setReport] = useState<Report>();
  const [review, setReview] = useState<Review>();
  const [action, setAction] = useState<string>();
  const [confirmed, setConfirmed] = useState(false);
  const generation = useRef(0);
  const draft: Draft = { adapter: adapter?.id || "", values };
  const select = (adapter: Adapter) => {
    setAdapter(adapter);
    setValues(
      Object.fromEntries(
        adapter.fields.map((field) => [field.id, field.default || ""]),
      ),
    );
    setReport(undefined);
    setReview(undefined);
    setError("");
    generation.current += 1;
  };
  const change = (id: string, value: string) => {
    setValues((previous) => ({ ...previous, [id]: value }));
    setReport(undefined);
    setReview(undefined);
    setConfirmed(false);
    generation.current += 1;
  };
  const run = async (label: string, work: () => Promise<void>) => {
    setError("");
    setBusy(label);
    try {
      await work();
    } catch (error) {
      setError(error instanceof Error ? error.message : "Setup failed");
    } finally {
      setBusy("");
    }
  };
  const poll = async (operation: string) => {
    let pending = true;
    const current = generation.current;
    while (pending) {
      await new Promise((resolve) =>
        setTimeout(resolve, workspace.policy.poll_interval_ms),
      );
      const result = await request<{ pending: boolean; report?: Report }>(
        operation,
      );
      pending = result.pending;
      if (current !== generation.current)
        throw new Error("Settings changed; test the new draft again.");
      if (result.report) setReport(result.report);
    }
  };
  const field = (field: Adapter["fields"][number]) => (
    <label key={field.id}>
      {field.label}
      {field.required ? " *" : ""}
      {field.kind.type === "choice" ? (
        <select
          value={values[field.id] || ""}
          disabled={!!busy}
          onChange={(event) => change(field.id, event.target.value)}
        >
          <option value="">Choose an option</option>
          {field.kind.options?.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
      ) : field.kind.type === "boolean" ? (
        <select
          value={values[field.id] || ""}
          disabled={!!busy}
          onChange={(event) => change(field.id, event.target.value)}
        >
          <option value="">Choose</option>
          <option value="true">Yes</option>
          <option value="false">No</option>
        </select>
      ) : (
        <input
          value={values[field.id] || ""}
          required={field.required}
          disabled={!!busy}
          maxLength={field.max_bytes}
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => change(field.id, event.target.value)}
        />
      )}
      <span className="field-help">{field.help}</span>
    </label>
  );
  return (
    <section className="wizard">
      <PageTitle
        eyebrow="CONFIGURE / ADD CONNECTION"
        title={
          adapter ? "Set up your connection" : "Choose an installed adapter"
        }
        description="Preparation, testing and configuration are separate steps. No device write access is granted."
        actions={
          <button disabled={!!busy} onClick={close}>
            Back to Configure
          </button>
        }
      />
      {error && <Message error>{error}</Message>}
      {!adapter ? (
        <div className="form-stack">
          {workspace.adapters.map((adapter) => (
            <button
              className="reference-item"
              key={adapter.id}
              onClick={() => select(adapter)}
            >
              <h2>{adapter.label}</h2>
              <p className="secondary">{adapter.description}</p>
            </button>
          ))}
          {!workspace.adapters.length && (
            <Empty title="No setup adapters available">
              Check the workspace error and installed adapter registry. A
              declaration file alone does not install a working implementation.
            </Empty>
          )}
        </div>
      ) : (
        <>
          <div className="wizard-layout">
            <div className="form-stack">
              <h2>{adapter.label}</h2>
              {adapter.fields
                .filter(
                  (field) =>
                    field.required ||
                    field.default === undefined ||
                    field.default === "",
                )
                .map(field)}
              <details>
                <summary>Advanced settings · supplied by this adapter</summary>
                <div className="form-grid">
                  {adapter.fields
                    .filter(
                      (field) =>
                        !field.required &&
                        field.default !== undefined &&
                        field.default !== "",
                    )
                    .map(field)}
                </div>
              </details>
            </div>
            <details className="wizard-notes">
              <summary>Connection guidance</summary>
              <h2>Before you connect</h2>
              <p>{adapter.description}</p>
              <details>
                <summary>Certificates and another owner’s approval</summary>
                <p>
                  Where mutual certificate trust is required, Kyubi verifies the
                  server and the server administrator separately approves
                  Kyubi’s public client certificate. Review the full fingerprint
                  with that owner. Testing does not grant either approval.
                </p>
              </details>
              <details>
                <summary>What happens next?</summary>
                <p>
                  Test these exact settings. Review and confirm the connection
                  configuration. Return to Configure to discover and choose
                  data, review meaning and separately activate collection.
                </p>
              </details>
            </details>
          </div>
          <div className="form-actions">
            <button
              disabled={!!busy}
              onClick={() =>
                void run("Testing connection", async () => {
                  setReview(undefined);
                  await request("setup_test", { draft });
                  await poll("setup_poll");
                })
              }
            >
              Test connection
            </button>
            {adapter.actions.map((item) => (
              <button
                key={item.id}
                disabled={!!busy}
                onClick={() =>
                  void run("Preparing review", async () => {
                    setAction(item.id);
                    setConfirmed(false);
                    setReview(
                      await request<Review>("setup_action_review", {
                        draft,
                        action: item.id,
                      }),
                    );
                  })
                }
              >
                {item.label}
              </button>
            ))}
            <button
              disabled={!!busy}
              className="primary"
              onClick={() =>
                void run("Reviewing connection", async () => {
                  setAction(undefined);
                  setConfirmed(false);
                  setReview(await request<Review>("setup_review", { draft }));
                })
              }
            >
              Review connection
            </button>
          </div>
          {busy && <Loading>{busy}…</Loading>}
          {report && <ReportView report={report} />}
          {review && (
            <section className="review-panel">
              <ReportView report={review.report} />
              <label className="check">
                <input
                  type="checkbox"
                  checked={confirmed}
                  onChange={(event) => setConfirmed(event.target.checked)}
                />
                I reviewed this exact action and independently checked any
                required trust evidence.
              </label>
              <div className="form-actions">
                <button disabled={!!busy} onClick={() => setReview(undefined)}>
                  Keep editing
                </button>
                <button
                  className="primary"
                  disabled={!confirmed || !!busy}
                  onClick={() =>
                    void run(
                      action
                        ? "Performing approved local preparation"
                        : "Saving reviewed connection",
                      async () => {
                        if (action) {
                          await request("setup_action_confirm", {
                            draft,
                            action,
                            digest: review.digest,
                          });
                          await poll("setup_action_poll");
                          setReview(undefined);
                        } else {
                          const result = await request<{
                            message: string;
                            source: string | null;
                            workspace: Workspace;
                          }>("setup_confirm", { draft, digest: review.digest });
                          setReview(undefined);
                          setReport(undefined);
                          setAdapter(undefined);
                          setValues({});
                          if (saved)
                            saved(
                              result.workspace,
                              result.message,
                              result.source,
                            );
                          else update(result.workspace);
                        }
                      },
                    )
                  }
                >
                  Confirm this action
                </button>
              </div>
            </section>
          )}
        </>
      )}
    </section>
  );
}
