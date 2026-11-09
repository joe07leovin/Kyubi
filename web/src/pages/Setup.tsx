import { useEffect, useId, useRef, useState } from "react";
import type {
  Adapter,
  Draft,
  Report,
  Review,
  Workspace,
  SettingsEditor,
} from "../types";
import { request } from "../api";
import {
  DetailDialog,
  Loading,
  Message,
  PageTitle,
  ReportView,
} from "../components";
import AdapterPicker from "../AdapterPicker";
export default function Setup({
  workspace,
  close,
  update,
  saved,
  editor,
  active = true,
  pending = false,
  failure,
}: {
  workspace: Workspace;
  close: () => void;
  update: (value: Workspace) => void;
  saved?: (value: Workspace, message: string, source: string | null) => void;
  editor?: SettingsEditor;
  active?: boolean;
  pending?: boolean;
  failure?: string;
}) {
  const [adapter, setAdapter] = useState<Adapter | undefined>(editor?.adapter);
  const [choosing, setChoosing] = useState(!editor);
  const [values, setValues] = useState<Record<string, string>>(
    editor?.draft.values || {},
  );
  const [busy, setBusy] = useState("");
  const blocked =
    !!busy || pending || !!workspace.readOnly || !!workspace.workspaceError;
  const [error, setError] = useState("");
  const [report, setReport] = useState<Report>();
  const [review, setReview] = useState<Review>();
  const [action, setAction] = useState<string>();
  const [confirmed, setConfirmed] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const generation = useRef(0);
  const fieldsRef = useRef<HTMLDivElement>(null);
  const formId = useId();
  useEffect(() => {
    if (active && !choosing && !review)
      fieldsRef.current
        ?.querySelector<HTMLInputElement | HTMLSelectElement>(
          "input:not(:disabled), select:not(:disabled)",
        )
        ?.focus();
  }, [active, choosing, review]);
  useEffect(() => {
    setReview(undefined);
    setReport(undefined);
    setConfirmed(false);
    generation.current += 1;
  }, [active]);
  const fixed = (id: string) => editor?.immutable.includes(id) || false;
  const primaryField = (field: Adapter["fields"][number]) =>
    fixed(field.id) ||
    field.default === undefined ||
    (field.required && field.default === "");
  const draft: Draft = { adapter: adapter?.id || "", values };
  const setupRequest = <T,>(
    operation: string,
    args: Record<string, unknown> = {},
  ) =>
    request<T>(
      operation,
      editor?.session
        ? { ...args, context: editor.session }
        : { ...args, new: true },
    );
  const select = (adapter: Adapter) => {
    setChoosing(false);
    if (adapter.id === draft.adapter) return;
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
      const result = await setupRequest<{ pending: boolean; report?: Report }>(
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
          aria-label={field.label}
          aria-describedby={`${formId}-${field.id}-help`}
          value={values[field.id] || ""}
          disabled={blocked || fixed(field.id)}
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
          aria-label={field.label}
          aria-describedby={`${formId}-${field.id}-help`}
          value={values[field.id] || ""}
          disabled={blocked || fixed(field.id)}
          onChange={(event) => change(field.id, event.target.value)}
        >
          <option value="">Choose</option>
          <option value="true">Yes</option>
          <option value="false">No</option>
        </select>
      ) : (
        <input
          aria-label={field.label}
          aria-describedby={`${formId}-${field.id}-help`}
          value={values[field.id] || ""}
          required={field.required}
          disabled={blocked || fixed(field.id)}
          maxLength={field.max_bytes}
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => change(field.id, event.target.value)}
        />
      )}
      <span id={`${formId}-${field.id}-help`} className="field-help">
        {field.help}
      </span>
      {fixed(field.id) && (
        <span className="field-help">Identity is fixed for this edit.</span>
      )}
    </label>
  );
  return (
    <section className="wizard onboarding-shell">
      <PageTitle
        eyebrow="CONFIGURE / ADD CONNECTION"
        title={
          editor
            ? editor.context.summary
            : !choosing && adapter
              ? `Connect with ${adapter.label}`
              : workspace.connections.length
                ? "Add a connection"
                : "Connect your first source"
        }
        description="Preparation, testing and configuration are separate steps. No device write access is granted."
        actions={
          editor || workspace.connections.length > 0 || workspace.hasDraft ? (
            <button
              disabled={!!busy || pending}
              onClick={() => {
                if (
                  editor &&
                  Object.entries(values).some(
                    ([id, value]) => value !== editor.draft.values[id],
                  )
                )
                  setLeaving(true);
                else close();
              }}
            >
              {editor || workspace.connections.length
                ? "Back to Configure"
                : "View retained data"}
            </button>
          ) : undefined
        }
      />
      {!editor && workspace.readOnly && (
        <Message error summary="Connection changes are unavailable">
          Another editor owns this workspace. Close it normally and restart web
          to connect a source. Existing data is preserved.
        </Message>
      )}
      {!editor && workspace.workspaceError && (
        <Message error summary="Workspace needs attention">
          {workspace.workspaceError}
        </Message>
      )}
      {error && <Message error>{error}</Message>}
      {failure && (
        <Message error expanded>
          {failure}
        </Message>
      )}
      {editor && <ReportView report={editor.context} />}
      {leaving && (
        <DetailDialog
          title="Unsaved settings edits"
          close={() => setLeaving(false)}
        >
          <p>
            These field edits have not been saved. Keep editing or explicitly
            discard them before returning.
          </p>
          <div className="form-actions">
            <button onClick={() => setLeaving(false)}>Keep editing</button>
            <button
              disabled={blocked}
              onClick={() => {
                setLeaving(false);
                close();
              }}
            >
              Discard these settings edits
            </button>
          </div>
        </DetailDialog>
      )}
      {choosing || !adapter ? (
        <AdapterPicker
          adapters={workspace.adapters}
          choose={select}
          disabled={blocked}
          limit={workspace.policy.page_records}
        />
      ) : (
        <>
          {!editor && (
            <div className="setup-stage">
              <span className="secondary">Connection details</span>
              <button
                className="text-button"
                disabled={blocked}
                onClick={() => setChoosing(true)}
              >
                Choose another adapter
              </button>
            </div>
          )}
          <div hidden={!!review}>
            <div className="wizard-layout">
              <div className="form-stack" ref={fieldsRef}>
                <h2>{adapter.label}</h2>
                {adapter.fields.filter(primaryField).map(field)}
                <details open={editor ? true : undefined}>
                  <summary>
                    Advanced settings · supplied by this adapter
                  </summary>
                  <div className="form-grid">
                    {adapter.fields
                      .filter((field) => !primaryField(field))
                      .map(field)}
                  </div>
                </details>
              </div>
              {!editor && (
                <details className="wizard-notes">
                  <summary>Connection guidance</summary>
                  <h2>Before you connect</h2>
                  <p>{adapter.description}</p>
                  <details>
                    <summary>Certificates and another owner’s approval</summary>
                    <p>
                      Where mutual certificate trust is required, Kyubi verifies
                      the server and the server administrator separately
                      approves Kyubi’s public client certificate. Review the
                      full fingerprint with that owner. Testing does not grant
                      either approval.
                    </p>
                  </details>
                  <details>
                    <summary>What happens next?</summary>
                    <p>
                      Test these exact settings. Review and confirm the
                      connection configuration. Return to Configure to discover
                      and choose data, review meaning and separately activate
                      collection.
                    </p>
                  </details>
                </details>
              )}
            </div>
            <div className="form-actions">
              <button
                disabled={blocked}
                onClick={() =>
                  void run(
                    editor ? "Testing settings" : "Testing connection",
                    async () => {
                      setReview(undefined);
                      await setupRequest("setup_test", { draft });
                      await poll("setup_poll");
                    },
                  )
                }
              >
                {editor ? "Test settings" : "Test connection"}
              </button>
              {adapter.actions.map((item) => (
                <button
                  key={item.id}
                  disabled={blocked}
                  onClick={() =>
                    void run("Preparing review", async () => {
                      setAction(item.id);
                      setConfirmed(false);
                      setReview(
                        await setupRequest<Review>("setup_action_review", {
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
                disabled={blocked}
                className="primary"
                onClick={() =>
                  void run(
                    editor ? "Reviewing settings" : "Reviewing connection",
                    async () => {
                      setAction(undefined);
                      setConfirmed(false);
                      setReview(
                        await setupRequest<Review>("setup_review", { draft }),
                      );
                    },
                  )
                }
              >
                {editor ? "Review settings" : "Review connection"}
              </button>
            </div>
            {report && <ReportView report={report} />}
          </div>
          {busy && <Loading>{busy}…</Loading>}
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
                <button disabled={blocked} onClick={() => setReview(undefined)}>
                  Keep editing
                </button>
                <button
                  className="primary"
                  disabled={!confirmed || blocked}
                  onClick={() =>
                    void run(
                      action
                        ? "Performing approved local preparation"
                        : "Saving reviewed connection",
                      async () => {
                        if (action) {
                          await setupRequest("setup_action_confirm", {
                            draft,
                            action,
                            digest: review.digest,
                          });
                          await poll("setup_action_poll");
                          setReview(undefined);
                        } else {
                          const result = await setupRequest<{
                            message: string;
                            source: string | null;
                            workspace: Workspace;
                          }>("setup_confirm", { draft, digest: review.digest });
                          setReview(undefined);
                          setReport(undefined);
                          setAdapter(undefined);
                          setChoosing(true);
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
      {!editor && (
        <details className="onboarding-schema">
          <summary>Where do I choose my company schema?</summary>
          <p>
            Model is the home for your contextual schema: the names, fields and
            relationships used to describe your data. Connection settings
            describe how to reach the source.
          </p>
          <p>
            Company-schema import and selection are not available in this copy.
            Model currently shows configured references. No schema is approved
            by connecting a source.
          </p>
        </details>
      )}
    </section>
  );
}
