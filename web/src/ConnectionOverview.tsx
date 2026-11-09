import { useState } from "react";
import type { Workspace } from "./types";
import { Chip, Empty } from "./components";

export default function ConnectionOverview({
  workspace,
  browse,
}: {
  workspace: Workspace;
  browse: (source: string) => void;
}) {
  const [query, setQuery] = useState("");
  const [page, setPage] = useState(0);
  const limit = workspace.policy.page_records;
  const matching = workspace.connections.filter((connection) =>
    `${connection.id} ${connection.description || ""}`
      .toLowerCase()
      .includes(query.trim().toLowerCase()),
  );
  return (
    <section className="onboarding" aria-label="Your connections">
      <p className="secondary">
        Choose a connection to discover or manage its data.
      </p>
      <label>
        Search connections
        <input
          type="search"
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setPage(0);
          }}
        />
      </label>
      <div className="onboarding-list">
        {matching.slice(page * limit, (page + 1) * limit).map((connection) => (
          <article key={connection.id} className="onboarding-item">
            <div>
              <h2>{connection.id}</h2>
              {connection.description && (
                <p className="secondary">{connection.description}</p>
              )}
              <Chip>Configured · live status in Operate</Chip>
            </div>
            <button
              onClick={() => browse(connection.id)}
              aria-label={`Browse data from ${connection.id}`}
            >
              Browse data
            </button>
          </article>
        ))}
      </div>
      {!matching.length && (
        <Empty
          title="No connections match"
          action={<button onClick={() => setQuery("")}>Clear search</button>}
        >
          Try another connection name.
        </Empty>
      )}
      {matching.length > limit && (
        <nav className="pagination" aria-label="Connection pages">
          <button disabled={!page} onClick={() => setPage(page - 1)}>
            Previous connections
          </button>
          <span>
            {page * limit + 1}–{Math.min((page + 1) * limit, matching.length)}{" "}
            of {matching.length}
          </span>
          <button
            disabled={(page + 1) * limit >= matching.length}
            onClick={() => setPage(page + 1)}
          >
            Next connections
          </button>
        </nav>
      )}
      {workspace.hasDraft && (
        <button className="text-button" onClick={() => browse("")}>
          View all retained data
        </button>
      )}
    </section>
  );
}
