import { useState } from "react";
import { Icon } from "./icons";

export const workspaces = [
  { id: "configure", name: "Configure" },
  { id: "operate", name: "Operate" },
  { id: "inspect", name: "Inspect" },
  { id: "business", name: "Business" },
  { id: "model", name: "Model" },
  { id: "ontology", name: "Ontology" },
] as const;
export type Route = (typeof workspaces)[number]["id"];

export default function Navigation({
  route,
  navigate,
  help,
}: {
  route: Route;
  navigate: (route: Route) => void;
  help: () => void;
}) {
  const [expanded, setExpanded] = useState(false);
  return (
    <aside
      className="workspace-navigation"
      data-expanded={expanded}
      aria-label="Kyubi navigation"
    >
      <button
        className="navigation-toggle"
        aria-label={expanded ? "Collapse navigation" : "Expand navigation"}
        aria-expanded={expanded}
        aria-controls="workspace-navigation"
        title={expanded ? "Collapse navigation" : "Expand navigation"}
        onClick={() => setExpanded(!expanded)}
      >
        <Icon name="sidebar" />
        <span className="rail-label">Kyubi</span>
      </button>
      <nav id="workspace-navigation" aria-label="Workspaces">
        {workspaces.map((item) => (
          <button
            key={item.id}
            className="workspace-link"
            data-workspace={item.id}
            aria-label={item.name}
            title={expanded ? undefined : item.name}
            aria-current={route === item.id ? "page" : undefined}
            onClick={() => navigate(item.id)}
          >
            <Icon name={item.id} />
            <span className="rail-label">{item.name}</span>
            {!expanded && (
              <span className="rail-tooltip" role="tooltip">
                {item.name}
              </span>
            )}
          </button>
        ))}
      </nav>
      <button
        className="workspace-link navigation-help"
        aria-label="Keyboard and help"
        title="Keyboard and help"
        onClick={help}
      >
        <Icon name="info" />
        <span className="rail-label">Help</span>
        {!expanded && (
          <span className="rail-tooltip" role="tooltip">
            Keyboard and help
          </span>
        )}
      </button>
    </aside>
  );
}
