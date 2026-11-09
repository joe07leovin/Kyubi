import { useEffect, useState } from "react";
import { request, useResource } from "../api";
import { Loading, Message } from "../components";
type View = {
  policy: Record<string, string | number>;
  base: string;
  source: string;
  activation: string;
};
export default function WebSettings({ close }: { close: () => void }) {
  const { data, error, loading, reload } = useResource<View>(
    "web_settings",
    {},
  );
  const [policy, setPolicy] = useState<View["policy"]>({});
  const [review, setReview] = useState<{
    digest: string;
    activation: string;
    changes: {
      field: string;
      before: string | number;
      after: string | number;
    }[];
  }>();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  const [saved, setSaved] = useState("");
  useEffect(() => {
    if (data) setPolicy(data.policy);
  }, [data]);
  const act = async (work: () => Promise<void>) => {
    setFailure("");
    setBusy(true);
    try {
      await work();
    } catch (error) {
      setFailure(
        error instanceof Error ? error.message : "Settings update failed",
      );
    } finally {
      setBusy(false);
    }
  };
  const change = (key: string, value: string | number) => {
    setPolicy((previous) => ({ ...previous, [key]: value }));
    setReview(undefined);
    setSaved("");
  };
  const field = (key: string, value: string | number) => (
    <div key={key}>
      <label htmlFor={`web-setting-${key}`}>{key.replaceAll("_", " ")}</label>
      {key === "theme" || key === "density" ? (
        <select
          id={`web-setting-${key}`}
          value={String(value)}
          onChange={(event) => change(key, event.target.value)}
        >
          {(key === "theme"
            ? ["paper", "ink"]
            : ["comfortable", "compact"]
          ).map((option) => (
            <option key={option}>{option}</option>
          ))}
        </select>
      ) : (
        <input
          id={`web-setting-${key}`}
          type="number"
          value={value}
          onChange={(event) => change(key, Number(event.target.value))}
        />
      )}
    </div>
  );
  return (
    <section className="edit-panel">
      <div className="section-title">
        <h2>Web interface settings</h2>
        <button disabled={busy} onClick={close}>
          Close settings
        </button>
      </div>
      {error && <Message error>{error}</Message>}
      {failure && <Message error>{failure}</Message>}
      {saved && (
        <Message summary="Settings saved - restart web">{saved}</Message>
      )}
      {loading ? (
        <Loading />
      ) : (
        data && (
          <>
            <p className="secondary">
              Authority: {data.source}. {data.activation}
            </p>
            <div className="form-grid">
              {["theme", "density"].map((key) => field(key, policy[key] || ""))}
            </div>
            <details>
              <summary>Server and catalogue budgets</summary>
              <div className="form-grid">
                {Object.entries(policy)
                  .filter(
                    ([key]) => !["version", "theme", "density"].includes(key),
                  )
                  .map(([key, value]) => field(key, value))}
              </div>
            </details>
            <div className="form-actions">
              <button
                disabled={busy}
                onClick={() => {
                  reload();
                  setReview(undefined);
                }}
              >
                Reload saved settings
              </button>
              <button
                className="primary"
                disabled={busy}
                onClick={() =>
                  void act(async () =>
                    setReview(
                      await request("web_settings_review", {
                        policy,
                        base: data.base,
                      }),
                    ),
                  )
                }
              >
                Review settings
              </button>
            </div>
            {review && (
              <section className="review-panel">
                <h3>Confirm desired web settings</h3>
                <p>{review.activation}</p>
                <div className="table-wrap">
                  <table>
                    <thead>
                      <tr>
                        <th>Setting</th>
                        <th>Before</th>
                        <th>After</th>
                      </tr>
                    </thead>
                    <tbody>
                      {review.changes.map((change) => (
                        <tr key={change.field}>
                          <td>{change.field.replaceAll("_", " ")}</td>
                          <td>{change.before}</td>
                          <td>{change.after}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
                <div className="form-actions">
                  <button disabled={busy} onClick={() => setReview(undefined)}>
                    Keep editing
                  </button>
                  <button
                    className="primary"
                    disabled={busy}
                    onClick={() =>
                      void act(async () => {
                        await request("web_settings_confirm", {
                          policy,
                          base: data.base,
                          digest: review.digest,
                        });
                        setReview(undefined);
                        setSaved(
                          "Desired web settings saved. Restart the web process to activate them. Collection and its active revision are unchanged.",
                        );
                        reload();
                      })
                    }
                  >
                    Save reviewed settings
                  </button>
                </div>
              </section>
            )}
          </>
        )
      )}
      {busy && <Loading>Validating web settings…</Loading>}
    </section>
  );
}
