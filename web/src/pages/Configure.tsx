import { useEffect, useRef, useState } from "react";
import type {
  Adapter,
  Catalogue,
  SettingsEditor,
  Signal,
  Workspace,
} from "../types";
import { identity, request, useDebounced, useResource } from "../api";
import {
  Chip,
  DetailDialog,
  Details,
  Empty,
  Loading,
  Message,
  PageTitle,
} from "../components";
import Setup from "./Setup";
import WebSettings from "./WebSettings";
import RuntimeSettings from "./RuntimeSettings";
import ConnectionPicker from "../ConnectionPicker";
import { Icon } from "../icons";
import ConnectionOverview from "../ConnectionOverview";
type Props = {
  workspace: Workspace;
  update: (value: Workspace) => void;
  operate?: () => void;
};
export default function Configure({ workspace, update, operate }: Props) {
  const [adding, setAdding] = useState(false);
  const [browsing, setBrowsing] = useState(false);
  const [query, setQuery] = useState("");
  const [offset, setOffset] = useState(0);
  const [source, setSource] = useState("");
  const [savedConnection, setSavedConnection] = useState<{
    message: string;
    source: string | null;
    title?: string;
  }>();
  const [settings, setSettings] = useState(false);
  const [owners, setOwners] = useState<Adapter[]>();
  const [editor, setEditor] = useState<SettingsEditor>();
  const [runtimeSettings, setRuntimeSettings] = useState(false);
  const [selected, setSelected] = useState<Map<string, Signal>>(new Map());
  const [detail, setDetail] = useState<Signal>();
  const [edit, setEdit] = useState(false);
  const [editScope, setEditScope] = useState<{
    ids: { source: string; address: string }[];
    revision: number;
  }>();
  const [fields, setFields] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [errorAction, setErrorAction] = useState("");
  const [review, setReview] = useState<{ summary: string; revision: number }>();
  const [confirmed, setConfirmed] = useState(false);
  const running = useRef(true);
  useEffect(
    () => () => {
      running.current = false;
    },
    [],
  );
  const debounced = useDebounced(query, workspace.policy.debounce_ms);
  const result = useResource<Catalogue>("catalogue", {
    query: debounced,
    offset,
    revision: workspace.revision,
    source,
  });
  useEffect(() => {
    setOffset(0);
  }, [debounced, workspace.revision]);
  const rows = result.data?.records || [];
  const visible = new Set(rows.map(identity));
  const hidden = [...selected.keys()].filter((key) => !visible.has(key)).length;
  const outsideScope = [...selected.values()].filter(
    (signal) => source && signal.source !== source,
  ).length;
  const changeSource = (value: string) => {
    setSource(value);
    setOffset(0);
  };
  const browse = (value: string) => {
    changeSource(value);
    setBrowsing(true);
  };
  const firstConnection = !workspace.connections.length && !browsing;
  const showingSetup = adding || firstConnection;
  const act = async (label: string, action: () => Promise<void>) => {
    setError("");
    setBusy(label);
    try {
      await action();
    } catch (error) {
      setErrorAction(label);
      setError(error instanceof Error ? error.message : "Operation failed");
    } finally {
      if (running.current) setBusy("");
    }
  };
  const discover = () =>
    act("Discovering data", async () => {
      await request("discover", { source, revision: workspace.revision });
      let done = false;
      while (!done && running.current) {
        await new Promise((resolve) =>
          setTimeout(resolve, workspace.policy.poll_interval_ms),
        );
        const state = await request<{
          pending: boolean;
          workspace?: Workspace;
        }>("poll_discovery");
        done = !state.pending;
        if (state.workspace) update(state.workspace);
      }
    });
  const chooseMany = (signals: Signal[], on: boolean) => {
    setError("");
    const next = new Map(selected);
    for (const signal of signals) {
      if (on) next.set(identity(signal), signal);
      else next.delete(identity(signal));
    }
    if (next.size > workspace.policy.selection_records) {
      setError(
        "This edit session has reached its configured selection budget. Apply or clear this selection before selecting another group.",
      );
      return;
    }
    setSelected(next);
  };
  const choose = (signal: Signal, on: boolean) => chooseMany([signal], on);
  const modify = (extra: Record<string, unknown>) =>
    act("Updating draft", async () => {
      const next = await request<Workspace>("edit", {
        ids: [...selected.values()].map(({ source, address }) => ({
          source,
          address,
        })),
        revision: workspace.revision,
        ...extra,
      });
      update(next);
      if (extra.fields) {
        setEdit(false);
        setEditScope(undefined);
        setFields({});
      }
      setReview(undefined);
    });
  const feedback = error ? (
    <Message error>
      <h3>
        {errorAction || "Workspace action"}
        {source && errorAction === "Discovering data" ? ` / ${source}` : ""}
      </h3>
      <p>
        {errorAction === "Discovering data"
          ? "Check the saved endpoint and whether the source is listening. Discovery does not change collection or grant trust. Retry after resolving the source."
          : "Review the reported result and recorded state before retrying. Your field edits remain available."}
      </p>
      <details>
        <summary>Original diagnostic</summary>
        <p>{error}</p>
      </details>
    </Message>
  ) : null;
  const openEditor = (operation: string, args: Record<string, string>) =>
    act("Opening settings", async () => {
      setEditor(await request<SettingsEditor>(operation, args));
      setDetail(undefined);
      setOwners(undefined);
    });
  return (
    <>
      <section hidden={!showingSetup || !!editor}>
        <Setup
          workspace={workspace}
          active={showingSetup && !editor}
          pending={!!busy}
          close={() => {
            setAdding(false);
            if (!workspace.connections.length && workspace.hasDraft)
              setBrowsing(true);
          }}
          update={(value) => {
            update(value);
            setAdding(false);
          }}
          saved={(value, message, savedSource) => {
            update(value);
            setSavedConnection({ message, source: savedSource });
            changeSource(savedSource || "");
            setAdding(false);
          }}
        />
      </section>
      {editor && (
        <Setup
          workspace={workspace}
          editor={editor}
          pending={!!busy}
          failure={error}
          close={() =>
            void act("Closing settings", async () => {
              if (editor.session)
                await request("setup_begin", { context: editor.session });
              else await request("setup_begin");
              setEditor(undefined);
            })
          }
          update={update}
          saved={(value, message) => {
            update(value);
            setSavedConnection({
              message,
              source: null,
              title: "Settings saved",
            });
            setEditor(undefined);
          }}
        />
      )}
      <section
        hidden={showingSetup || !!editor}
        className={browsing ? undefined : "onboarding-shell"}
      >
        <PageTitle
          eyebrow="CONFIGURE · F1"
          title={browsing ? "Connection data" : "Connections"}
          description="Choose what Kyubi collects, review its meaning and activate an exact revision."
          actions={
            <>
              {browsing && (
                <button disabled={!!busy} onClick={() => setBrowsing(false)}>
                  Back to connections
                </button>
              )}
              <details className="connection-picker">
                <summary>Settings</summary>
                <div className="picker-popup">
                  <button onClick={() => setSettings(!settings)}>
                    Interface settings
                  </button>
                  <button
                    disabled={
                      !!busy || workspace.readOnly || !!workspace.workspaceError
                    }
                    onClick={() =>
                      void act("Loading operational settings", async () =>
                        setOwners(
                          await request<Adapter[]>("component_settings"),
                        ),
                      )
                    }
                  >
                    Operational settings
                  </button>
                </div>
              </details>
              <button
                className="primary"
                onClick={() => setAdding(true)}
                disabled={
                  !!busy || workspace.readOnly || !!workspace.workspaceError
                }
              >
                Add connection
              </button>
            </>
          }
        />
        {settings && <WebSettings close={() => setSettings(false)} />}
        {owners && (
          <DetailDialog
            title="Operational settings"
            close={() => setOwners(undefined)}
          >
            <p className="secondary">
              Choose the component that owns these settings. Testing, saving and
              activation remain separate.
            </p>
            <button
              onClick={() => {
                setOwners(undefined);
                setRuntimeSettings(true);
              }}
            >
              Runtime settings
            </button>
            {!owners.length && (
              <p>No operational settings owners are available.</p>
            )}
            <div className="form-stack">
              {owners.map((owner) => (
                <button
                  key={owner.id}
                  disabled={!!busy}
                  onClick={() =>
                    void openEditor("setup_edit_component", { owner: owner.id })
                  }
                >
                  <strong>{owner.label}</strong>
                  <p className="secondary">{owner.description}</p>
                </button>
              ))}
            </div>
            {feedback}
          </DetailDialog>
        )}
        {runtimeSettings && (
          <RuntimeSettings
            policy={workspace.policy}
            close={() => setRuntimeSettings(false)}
          />
        )}
        {workspace.readOnly && (
          <Message
            expanded
            summary="Editing unavailable: another editor owns this draft"
          >
            Read-only retained catalogue: another editor owns the workspace
            draft. You can search and inspect here. Close that editor normally
            and restart web before saving or activating changes.
          </Message>
        )}
        {workspace.workspaceError && (
          <Message
            error
            expanded
            summary="Workspace unavailable: resolve the reported error"
          >
            {workspace.workspaceError} Resolve the reported workspace error,
            then reopen the web interface. Existing configuration remains in
            place.
          </Message>
        )}
        {!workspace.connections.length && feedback}
        {savedConnection && (
          <Message
            expanded
            summary={savedConnection.title || "Connection configuration saved"}
          >
            <p>{savedConnection.message}</p>
            <p>
              {savedConnection.title
                ? "Follow the owning component's activation guidance above. Saving is not runtime activation."
                : savedConnection.source
                  ? `Next: discover data from ${savedConnection.source}.`
                  : "Choose the saved connection, then discover its data."}{" "}
              {!savedConnection.title &&
                "Saving a connection does not start collection."}
            </p>
          </Message>
        )}
        {!browsing && workspace.connections.length > 0 && (
          <ConnectionOverview workspace={workspace} browse={browse} />
        )}
        <section hidden={!browsing}>
          {workspace.connections.length > 0 && (
            <>
              <div className="toolbar connection-toolbar">
                <ConnectionPicker
                  label="Connection"
                  value={source}
                  change={changeSource}
                  items={workspace.connections.map((c) => c.id)}
                  limit={workspace.policy.page_records}
                />
                <button
                  onClick={() => void discover()}
                  disabled={!source || !!busy || workspace.readOnly}
                >
                  <Icon name="refresh" /> Discover data
                </button>
                <button
                  disabled={
                    !source ||
                    !!busy ||
                    workspace.readOnly ||
                    !!workspace.workspaceError
                  }
                  onClick={() =>
                    void openEditor("setup_edit_connection", { source })
                  }
                >
                  Connection settings
                </button>
                {!source && (
                  <span className="secondary">
                    Choose one connection to enable discovery. The catalogue
                    currently includes all connections.
                  </span>
                )}
                {feedback}
                {busy && (
                  <button
                    onClick={() =>
                      void request("cancel")
                        .then(() => setBusy(""))
                        .catch((error) => setError(error.message))
                    }
                  >
                    Cancel discovery
                  </button>
                )}
              </div>
            </>
          )}
          {busy && <Loading>{busy}…</Loading>}
          {!workspace.hasDraft ? (
            <Empty
              title="Choose a connection to discover data"
              action={
                !workspace.connections.length ? (
                  <button onClick={() => setAdding(true)}>
                    Add your first connection
                  </button>
                ) : undefined
              }
            >
              Discovery reads source metadata. It does not enable collection,
              approve mappings or grant write access.
            </Empty>
          ) : (
            <>
              <div className="section-title">
                <h2>Signal catalogue</h2>
                <span className="secondary">
                  {workspace.total.toLocaleString()} retained entries ·{" "}
                  {workspace.saved ? "Draft saved" : "Unsaved draft"}
                </span>
              </div>
              <p className="secondary">
                Catalogue scope: {source || "All connections"}. Retained
                metadata is not live data. Collection flags below describe
                desired configuration.
              </p>
              <div className="actions">
                <span className="secondary">
                  {workspace.saved
                    ? "Draft saved; runtime activation is not confirmed here."
                    : "Draft changes are not saved or activated."}
                </span>
                {operate && (
                  <button onClick={operate}>Check runtime in Operate</button>
                )}
              </div>
              <div className="toolbar">
                <label className="grow">
                  Search catalogue
                  <input
                    type="search"
                    value={query}
                    onChange={(event) => setQuery(event.target.value)}
                    placeholder={
                      'Find a name, or source:"connection name" collect:on'
                    }
                  />
                </label>
                <button onClick={result.reload} disabled={!!busy}>
                  Refresh view
                </button>
              </div>
              <details>
                <summary>Query help and catalogue scope</summary>
                <p className="secondary">
                  Text uses the catalogue full-text index. Exact field filters:
                  source, name, equipment, site, area, unit, collect and
                  mapping. Combine with AND; quote values containing spaces.
                  This first query version does not support OR, NOT or groups.
                  It searches metadata, not live values or the WAL.
                </p>
              </details>
              <div className="selection-bar">
                <span>
                  {selected.size} selected
                  {hidden ? ` · ${hidden} outside this page` : ""}
                  {outsideScope
                    ? ` · ${outsideScope} outside this connection scope`
                    : ""}
                </span>
                <button
                  hidden={!selected.size}
                  onClick={() => setSelected(new Map())}
                  disabled={!selected.size}
                >
                  Clear selection
                </button>
                <button
                  hidden={!selected.size}
                  disabled={!selected.size || !!busy || workspace.readOnly}
                  onClick={() => void modify({ collect: true })}
                >
                  Enable collection
                </button>
                <button
                  hidden={!selected.size}
                  disabled={!selected.size || !!busy || workspace.readOnly}
                  onClick={() => void modify({ collect: false })}
                >
                  Disable collection
                </button>
                <button
                  hidden={!selected.size && !editScope}
                  disabled={
                    (!selected.size && !editScope) ||
                    !!busy ||
                    workspace.readOnly
                  }
                  onClick={() => {
                    if (!editScope)
                      setEditScope({
                        ids: [...selected.values()].map(
                          ({ source, address }) => ({ source, address }),
                        ),
                        revision: workspace.revision,
                      });
                    setEdit(true);
                  }}
                >
                  Edit meaning
                </button>
                <div className="actions draft-actions">
                  <button
                    disabled={!!busy || !!editScope || workspace.readOnly}
                    onClick={() =>
                      void act("Saving draft", async () =>
                        update(
                          await request<Workspace>("save", {
                            revision: workspace.revision,
                          }),
                        ),
                      )
                    }
                  >
                    Save draft
                  </button>
                  <button
                    className="primary"
                    disabled={!!busy || !!editScope || workspace.readOnly}
                    onClick={() =>
                      void act("Validating revision", async () => {
                        setReview(
                          await request("review", {
                            revision: workspace.revision,
                          }),
                        );
                        setConfirmed(false);
                      })
                    }
                  >
                    Review changes
                  </button>
                </div>
              </div>
              {result.error && <Message error>{result.error}</Message>}
              {result.loading ? (
                <Loading>Searching indexed catalogue…</Loading>
              ) : (
                <div>
                  <div>
                    <div className="table-wrap">
                      <table className="tag-table">
                        <thead>
                          <tr>
                            <th>
                              <input
                                type="checkbox"
                                aria-label="Select this page"
                                checked={
                                  rows.length > 0 &&
                                  rows.every((row) =>
                                    selected.has(identity(row)),
                                  )
                                }
                                onChange={(event) => {
                                  const on = event.target.checked;
                                  chooseMany(rows, on);
                                }}
                              />
                            </th>
                            <th>Signal / source</th>
                            <th>Equipment</th>
                            <th>Collect</th>
                            <th>Mapping</th>
                          </tr>
                        </thead>
                        <tbody>
                          {rows.map((row) => (
                            <tr
                              key={identity(row)}
                              aria-selected={selected.has(identity(row))}
                            >
                              <td>
                                <input
                                  type="checkbox"
                                  aria-label={`Select ${row.name}`}
                                  checked={selected.has(identity(row))}
                                  onChange={(event) =>
                                    choose(row, event.target.checked)
                                  }
                                />
                              </td>
                              <td>
                                <button
                                  className="link-button tag-name"
                                  onClick={() => setDetail(row)}
                                >
                                  {row.name}
                                </button>
                                <div className="tag-source">{row.source}</div>
                              </td>
                              <td>{row.equipment || "Unassigned"}</td>
                              <td>
                                <Chip
                                  tone={
                                    row.collect === "on" ? "good" : "neutral"
                                  }
                                >
                                  {row.collect === "on" ? "Enabled" : "Off"}
                                </Chip>
                              </td>
                              <td>
                                {row.mapping === "Confirmed"
                                  ? "Reviewed"
                                  : row.mapping === "Ignore"
                                    ? "Excluded"
                                    : "Needs review"}
                              </td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                    {!rows.length && (
                      <Empty title="No catalogue entries match">
                        Change the search or discover metadata from another
                        connection. Existing selections are retained until you
                        clear them.
                      </Empty>
                    )}
                    <div className="pagination">
                      <span>
                        {result.data?.total.toLocaleString()} matches · page{" "}
                        {Math.floor(offset / workspace.policy.page_records) + 1}
                      </span>
                      <div className="actions">
                        <button
                          disabled={!offset}
                          onClick={() =>
                            setOffset(
                              Math.max(
                                0,
                                offset - workspace.policy.page_records,
                              ),
                            )
                          }
                        >
                          Previous
                        </button>
                        <button
                          disabled={
                            offset + workspace.policy.page_records >=
                            (result.data?.total || 0)
                          }
                          onClick={() =>
                            setOffset(offset + workspace.policy.page_records)
                          }
                        >
                          Next
                        </button>
                      </div>
                    </div>
                  </div>
                  {detail && (
                    <DetailDialog
                      title="Signal details"
                      close={() => setDetail(undefined)}
                    >
                      <Details
                        rows={Object.entries(detail).map(([name, value]) => [
                          name,
                          value,
                        ])}
                      />
                      <button
                        disabled={
                          !!busy ||
                          workspace.readOnly ||
                          !!workspace.workspaceError
                        }
                        onClick={() =>
                          void openEditor("setup_edit_source", {
                            source: detail.source,
                            address: detail.address,
                          })
                        }
                      >
                        Read settings
                      </button>
                      {feedback}
                    </DetailDialog>
                  )}
                </div>
              )}
              {edit && (
                <DetailDialog
                  title={`Edit meaning for ${editScope?.ids.length} selected signals`}
                  close={() => setEdit(false)}
                >
                  {feedback}
                  <p className="secondary">
                    Blank untouched fields stay unchanged. These are the
                    existing workspace mapping fields; importing a company-owned
                    schema is still being implemented.
                  </p>
                  <form
                    onSubmit={(event) => {
                      event.preventDefault();
                      void modify({
                        fields,
                        ids: editScope?.ids,
                        revision: editScope?.revision,
                      });
                    }}
                  >
                    <div className="form-grid">
                      {[
                        "site",
                        "area",
                        "unit",
                        "equipment",
                        "signal",
                        "uom",
                        "class",
                        "measure",
                        "batch_role",
                      ].map((field) => (
                        <label key={field}>
                          {(
                            {
                              unit: "Process unit",
                              uom: "Unit of measure",
                              class: "Equipment class",
                              batch_role: "Batch role",
                            } as Record<string, string>
                          )[field] || field}
                          <input
                            value={fields[field] || ""}
                            onChange={(event) =>
                              setFields((previous) => ({
                                ...previous,
                                [field]: event.target.value,
                              }))
                            }
                          />
                        </label>
                      ))}
                    </div>
                    <div className="form-actions">
                      <button type="button" onClick={() => setEdit(false)}>
                        Keep editing later
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          setFields({});
                          setEditScope(undefined);
                          setEdit(false);
                        }}
                      >
                        Discard these field edits
                      </button>
                      <button className="primary" disabled={!!busy}>
                        Update draft
                      </button>
                    </div>
                  </form>
                </DetailDialog>
              )}
              {review && (
                <DetailDialog
                  title="Review configuration changes"
                  close={() => setReview(undefined)}
                >
                  <p className="review-lines">{review.summary}</p>
                  <p className="secondary">
                    This review covers the whole workspace revision, including
                    changes outside the current connection filter.
                  </p>
                  <label className="check">
                    <input
                      type="checkbox"
                      checked={confirmed}
                      onChange={(event) => setConfirmed(event.target.checked)}
                    />
                    I reviewed this exact revision and its activation
                    requirements.
                  </label>
                  <div className="form-actions">
                    <button onClick={() => setReview(undefined)}>
                      Keep editing
                    </button>
                    <button
                      className="primary"
                      disabled={
                        !confirmed ||
                        !!busy ||
                        review.revision !== workspace.revision
                      }
                      onClick={() =>
                        void act("Applying reviewed revision", async () => {
                          update(
                            await request<Workspace>("apply", {
                              revision: review.revision,
                              confirmed: true,
                            }),
                          );
                          setReview(undefined);
                        })
                      }
                    >
                      Apply reviewed revision
                    </button>
                  </div>
                </DetailDialog>
              )}
              <details>
                <summary>Workspace provenance and limits</summary>
                <p className="secondary">{workspace.notice}</p>
                <p className="secondary">
                  Catalogue metadata is not a live reading. Desired collection
                  and the collector’s active revision must be checked separately
                  in Operate.
                </p>
              </details>
            </>
          )}
        </section>
      </section>
    </>
  );
}
