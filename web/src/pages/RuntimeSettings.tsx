import { useEffect, useState } from "react";
import { request } from "../api";
import type { Policy } from "../types";
import { DetailDialog, Loading, Message } from "../components";
type View = {
  revision: string;
  fields: { name: string; value: string; zeroAllowed: boolean }[];
};
type Review = { expected: string; name: string; before: string; value: string };
export default function RuntimeSettings({
  policy,
  close,
}: {
  policy: Policy;
  close: () => void;
}) {
  const [view, setView] = useState<View>();
  const [query, setQuery] = useState("");
  const [name, setName] = useState("");
  const [value, setValue] = useState("");
  const [review, setReview] = useState<Review>();
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const poll = async ({ job }: { job: string }) => {
    let result: { pending: boolean; view?: View };
    do {
      await new Promise((resolve) =>
        setTimeout(resolve, policy.poll_interval_ms),
      );
      result = await request("setup_runtime_poll", { job });
    } while (result.pending);
    if (!result.view)
      throw new Error("Runtime settings response is incomplete");
    return result.view;
  };
  const act = async (work: () => Promise<void>) => {
    setBusy(true);
    setError("");
    try {
      await work();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Runtime settings unavailable");
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => {
    let active = true;
    setBusy(true);
    void request<{ job: string }>("setup_runtime_load")
      .then(poll)
      .then((next) => {
        if (active) setView(next);
      })
      .catch((e) => {
        if (active) setError(e.message);
      })
      .finally(() => {
        if (active) setBusy(false);
      });
    return () => {
      active = false;
    };
  }, []);
  const change = () => {
    setReview(undefined);
    setConfirmed(false);
    setSaved(false);
  };
  const field = view?.fields.find((f) => f.name === name);
  return (
    <DetailDialog
      title="Runtime settings"
      canClose={!busy}
      close={() => {
        if (!busy) {
          if (field && value !== field.value) setLeaving(true);
          else close();
        }
      }}
    >
      <p className="secondary">
        Desired revision in the existing settings repository. Units are included
        in each field ID. Save retains a desired value; affected processes keep
        their captured settings until restarted or reopened.
      </p>
      {busy && <Loading>Reading or saving runtime settings…</Loading>}
      {error && (
        <Message error expanded>
          {error}
        </Message>
      )}
      {saved && (
        <Message expanded summary="Runtime setting saved">
          Reopen or restart the affected process, then check its observed state.
          Saving is not activation proof.
        </Message>
      )}
      {leaving && (
        <section className="review-panel">
          <h3>Unsaved runtime edits</h3>
          <p>This proposed value has not been saved.</p>
          <div className="form-actions">
            <button onClick={() => setLeaving(false)}>
              Keep editing runtime settings
            </button>
            <button onClick={close}>Discard runtime edits</button>
          </div>
        </section>
      )}
      {view && (
        <>
          <label>
            Find runtime setting
            <input
              type="search"
              value={query}
              disabled={busy}
              onChange={(e) => setQuery(e.target.value)}
            />
          </label>
          <label>
            Runtime field
            <select
              value={name}
              disabled={busy}
              onChange={(e) => {
                setName(e.target.value);
                setValue(
                  view.fields.find((f) => f.name === e.target.value)?.value ||
                    "",
                );
                change();
              }}
            >
              <option value="">Choose a field</option>
              {view.fields
                .filter(
                  (f) =>
                    f.name.toLowerCase().includes(query.toLowerCase()) ||
                    f.name === name,
                )
                .map((f) => (
                  <option key={f.name} value={f.name}>
                    {f.name}
                  </option>
                ))}
            </select>
          </label>
          {field && (
            <>
              <p>
                Saved value: {field.value}.{" "}
                {field.zeroAllowed
                  ? "Zero is allowed."
                  : "A positive value is required."}
              </p>
              <label>
                Proposed value
                <input
                  inputMode="numeric"
                  value={value}
                  disabled={busy}
                  onChange={(e) => {
                    setValue(e.target.value);
                    change();
                  }}
                />
              </label>
              <button
                disabled={busy || !/^\d+$/.test(value) || value === field.value}
                onClick={() => {
                  setReview({
                    expected: view.revision,
                    name,
                    before: field.value,
                    value,
                  });
                  setConfirmed(false);
                }}
              >
                Review runtime change
              </button>
            </>
          )}
          {review && (
            <section className="review-panel">
              <h3>Review runtime change</h3>
              <p>
                {review.name}: {review.before} → {review.value}
              </p>
              <label className="check">
                <input
                  type="checkbox"
                  checked={confirmed}
                  disabled={busy}
                  onChange={(e) => setConfirmed(e.target.checked)}
                />
                I reviewed this exact runtime setting and its activation
                requirements.
              </label>
              <div className="form-actions">
                <button disabled={busy} onClick={() => setReview(undefined)}>
                  Keep editing
                </button>
                <button
                  className="primary"
                  disabled={busy || !confirmed}
                  onClick={() =>
                    void act(async () => {
                      const job = await request<{ job: string }>(
                        "setup_runtime_save",
                        {
                          ...review,
                          confirmed: true,
                        },
                      );
                      const next = await poll(job);
                      setView(next);
                      setValue(
                        next.fields.find((f) => f.name === review.name)
                          ?.value || "",
                      );
                      setReview(undefined);
                      setSaved(true);
                    })
                  }
                >
                  Save reviewed runtime setting
                </button>
              </div>
            </section>
          )}
        </>
      )}
    </DetailDialog>
  );
}
