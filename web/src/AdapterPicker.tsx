import { useState } from "react";
import type { Adapter } from "./types";
import { DetailDialog, Empty } from "./components";
import { Icon } from "./icons";

/** Presents the registered implementations; never treats a description as installed code. */
export default function AdapterPicker({
  adapters,
  choose,
  disabled,
  limit,
}: {
  adapters: Adapter[];
  choose: (adapter: Adapter) => void;
  disabled: boolean;
  limit: number;
}) {
  const [query, setQuery] = useState("");
  const [page, setPage] = useState(0);
  const [help, setHelp] = useState(false);
  const matching = adapters.filter((adapter) =>
    `${adapter.label} ${adapter.description} ${adapter.id}`
      .toLowerCase()
      .includes(query.trim().toLowerCase()),
  );
  const visible = matching.slice(page * limit, (page + 1) * limit);
  return (
    <div className="onboarding">
      <p className="secondary">Choose an installed adapter to get started.</p>
      <label>
        Search adapters
        <input
          type="search"
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setPage(0);
          }}
          placeholder="Search by name or capability"
        />
      </label>
      <section aria-label="Installed adapters" className="onboarding-list">
        {visible.map((adapter) => (
          <article className="onboarding-item" key={adapter.id}>
            <div>
              <h2>{adapter.label}</h2>
              <p className="secondary">{adapter.description}</p>
            </div>
            <button
              className="primary"
              disabled={disabled}
              aria-label={`Connect with ${adapter.label}`}
              onClick={() => choose(adapter)}
            >
              Connect <Icon name="configure" />
            </button>
          </article>
        ))}
        {!matching.length && (
          <Empty
            title={
              adapters.length
                ? "No adapters match"
                : "No installed adapters available"
            }
            action={
              query ? (
                <button onClick={() => setQuery("")}>Clear search</button>
              ) : undefined
            }
          >
            {adapters.length
              ? "Try another name or clear the search."
              : "Check the workspace notice or ask your administrator to register a supported adapter."}
          </Empty>
        )}
      </section>
      {matching.length > limit && (
        <nav className="pagination" aria-label="Adapter pages">
          <button disabled={!page} onClick={() => setPage(page - 1)}>
            Previous adapters
          </button>
          <span>
            {page * limit + 1}–{Math.min((page + 1) * limit, matching.length)}{" "}
            of {matching.length}
          </span>
          <button
            disabled={(page + 1) * limit >= matching.length}
            onClick={() => setPage(page + 1)}
          >
            Next adapters
          </button>
        </nav>
      )}
      <div className="onboarding-secondary">
        <span className="secondary">Can’t find your adapter?</span>
        <button className="text-button" onClick={() => setHelp(true)}>
          Add an adapter
        </button>
      </div>
      {help && (
        <DetailDialog title="Add an adapter" close={() => setHelp(false)}>
          <h3>Adapter installation is not available in this copy</h3>
          <p>
            The installed list comes from Kyubi’s registered implementations.
            Ask your administrator to register a supported implementation, then
            restart web to refresh the list.
          </p>
          <p>
            External driver libraries such as PLC4X need a compatible Kyubi
            bridge. That bridge and package installation are not implemented
            here. Adding a library or a declaration file alone does not make an
            adapter usable.
          </p>
          <button onClick={() => setHelp(false)}>
            Back to installed adapters
          </button>
        </DetailDialog>
      )}
    </div>
  );
}
