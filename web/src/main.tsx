import { lazy, Suspense, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import type { Workspace } from "./types";
import { request, setSessionProof } from "./api";
import { Loading, Message } from "./components";
import Configure from "./pages/Configure";
const Operate = lazy(() => import("./pages/Operate"));
const Inspect = lazy(() => import("./pages/Inspect"));
const Business = lazy(() => import("./pages/Business"));
const Model = lazy(() => import("./pages/Model"));
const Ontology = lazy(() => import("./pages/Ontology"));
const navigation = [
  {
    id: "configure",
    name: "Configure",
    key: "F1",
    description: "Connections and data",
  },
  {
    id: "operate",
    name: "Operate",
    key: "F2",
    description: "Runtime and delivery",
  },
  {
    id: "inspect",
    name: "Inspect",
    key: "F3",
    description: "Original evidence",
  },
  {
    id: "business",
    name: "Business",
    key: "F4",
    description: "Resources and actions",
  },
  {
    id: "model",
    name: "Model",
    key: "F5",
    description: "Entities and schemas",
  },
  {
    id: "ontology",
    name: "Ontology",
    key: "F6",
    description: "Meaning and relationships",
  },
] as const;
type Route = (typeof navigation)[number]["id"];
function App() {
  const [paired, setPaired] = useState<boolean>();
  const [code, setCode] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [workspace, setWorkspace] = useState<Workspace>();
  const [route, setRoute] = useState<Route>("configure");
  const [help, setHelp] = useState(false);
  useEffect(() => {
    void fetch("/api/v1/session", { credentials: "same-origin" })
      .then((r) => r.json())
      .then((value) => setPaired(value.paired))
      .catch(() =>
        setError(
          "Local server unavailable. Keep kyubi web running and reload.",
        ),
      );
  }, []);
  useEffect(() => {
    if (paired)
      void request<Workspace>("workspace")
        .then(setWorkspace)
        .catch((error) => setError(error.message));
  }, [paired]);
  useEffect(() => {
    const navigate = (event: KeyboardEvent) => {
      if (!event.altKey || !event.shiftKey || event.ctrlKey || event.metaKey)
        return;
      const item = navigation.find(
        (_, index) => event.code === `Digit${index + 1}`,
      );
      if (item) {
        event.preventDefault();
        setRoute(item.id);
      }
    };
    document.addEventListener("keydown", navigate);
    return () => document.removeEventListener("keydown", navigate);
  }, []);
  const pair = async () => {
    setBusy(true);
    setError("");
    try {
      const response = await fetch("/api/v1/session", {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "X-Kyubi-Request": "local",
        },
        body: JSON.stringify({ code }),
      });
      const value = await response.json();
      if (!response.ok) throw new Error(value.error);
      setCode("");
      setSessionProof(value.proof);
      setPaired(true);
    } catch (error) {
      setError(error instanceof Error ? error.message : "Pairing failed");
    } finally {
      setBusy(false);
    }
  };
  const policy = workspace?.policy;
  return (
    <div
      className="application"
      data-theme={policy?.theme}
      data-density={policy?.density}
    >
      <a href="#main" className="skip-link">
        Skip to workspace
      </a>
      <aside className="navigation">
        <div className="brand">
          <span className="brand-mark" aria-hidden="true" />
          <strong>Kyubi</strong>
          <span className="brand-caption">Local execution runtime</span>
        </div>
        <nav aria-label="Workspaces">
          {navigation.map((item) => (
            <button
              key={item.id}
              className="nav-item"
              aria-current={route === item.id ? "page" : undefined}
              onClick={() => setRoute(item.id)}
            >
              <span>
                <span className="nav-name">{item.name}</span>
                <span className="nav-description">{item.description}</span>
              </span>
              <kbd>{item.key}</kbd>
            </button>
          ))}
        </nav>
        <div className="nav-bottom">
          <span className="local-indicator">Local workspace</span>
          <button className="text-button" onClick={() => setHelp(!help)}>
            Keyboard and help
          </button>
        </div>
      </aside>
      <div className="main-shell">
        <header className="app-bar">
          <span>{navigation.find((item) => item.id === route)?.name}</span>
          <span className="app-state">
            {paired ? "Browser paired · local session" : "Private local access"}
          </span>
        </header>
        <main id="main">
          {help && (
            <section className="help-panel">
              <h2>Move between workspaces</h2>
              <p>
                Use the navigation buttons or Alt + Shift + 1–6. F1–F6 identify
                the familiar Kyubi workspaces; browser function-key behaviours
                remain available.
              </p>
              <p>
                Tab moves through controls. Back inside a form preserves your
                work. Saving and activation are separate actions.
              </p>
              <button onClick={() => setHelp(false)}>Close help</button>
            </section>
          )}
          {error && <Message error>{error}</Message>}
          {paired === undefined ? (
            <Loading>Checking local session…</Loading>
          ) : !paired ? (
            <section className="pairing">
              <p className="eyebrow">PRIVATE LOCAL ACCESS</p>
              <h1>Open your workspace</h1>
              <p>
                Enter the one-use pairing code shown by <code>kyubi web</code>{" "}
                on this computer. It authorizes this browser to access the
                workspace.
              </p>
              <form
                onSubmit={(event) => {
                  event.preventDefault();
                  void pair();
                }}
              >
                <label>
                  Pairing code
                  <input
                    type="password"
                    autoComplete="off"
                    value={code}
                    onChange={(event) => setCode(event.target.value)}
                    required
                  />
                </label>
                <button className="primary" disabled={busy}>
                  {busy ? "Pairing…" : "Pair browser"}
                </button>
              </form>
              <p className="secondary">
                Local HTTP loopback. Remote access is disabled. Keep the code
                private. After a page refresh, use the next one-use code printed
                in the terminal; the server retains your draft.
              </p>
            </section>
          ) : !workspace ? (
            <Loading>Opening retained workspace…</Loading>
          ) : (
            <>
              <section hidden={route !== "configure"}>
                <Configure workspace={workspace} update={setWorkspace} />
              </section>
              <Suspense fallback={<Loading>Opening {route}…</Loading>}>
                {route === "operate" && <Operate policy={workspace.policy} />}
                {route === "inspect" && <Inspect policy={workspace.policy} />}
                {route === "business" && <Business policy={workspace.policy} />}
                {route === "model" && <Model policy={workspace.policy} />}
                {route === "ontology" && <Ontology policy={workspace.policy} />}
              </Suspense>
            </>
          )}
        </main>
      </div>
    </div>
  );
}
const root = document.getElementById("root");
if (root) createRoot(root).render(<App />);
