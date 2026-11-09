import { useState } from "react";
import type { Adapter } from "./types";
import { Empty, Message, Loading, Chip } from "./components";
import { Icon } from "./icons";
import { useResource } from "./api";
import PackageImport, { type InstalledPackage } from "./PackageImport";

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
  const packages = useResource<{ packages: InstalledPackage[] }>(
    "package_list",
    {},
  );
  const [receipt, setReceipt] = useState<InstalledPackage>();
  const entries: { adapter: Adapter; package?: InstalledPackage }[] = [
    ...adapters.map((adapter) => ({ adapter })),
    ...(packages.data?.packages || []).map((p) => ({
      adapter: p.manifest.setup,
      package: p,
    })),
  ];
  const matching = entries.filter(({ adapter, package: p }) =>
    `${adapter.label} ${adapter.description} ${adapter.id} ${p?.manifest.protocols.join(" ") || ""}`
      .toLowerCase()
      .includes(query.trim().toLowerCase()),
  );
  const visible = matching.slice(page * limit, (page + 1) * limit);
  return (
    <div className="adapter-browser">
      {help ? (
        <PackageImport
          disabled={disabled}
          close={() => setHelp(false)}
          installed={(value) => {
            setReceipt(value);
            setHelp(false);
            packages.reload();
          }}
        />
      ) : (
        <>
          <header className="section-title">
            <h2>Installed adapters</h2>
            <button disabled={disabled} onClick={() => setHelp(true)}>
              Import package
            </button>
          </header>
          <p className="secondary">
            Choose an installed adapter to get started.
          </p>
          <label className="adapter-search">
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
          {packages.loading && <Loading>Checking installed packages…</Loading>}
          {packages.error && (
            <Message error>
              {packages.error}
              <button onClick={packages.reload}>Retry package list</button>
            </Message>
          )}
          {receipt && (
            <Message expanded summary="Package installed">
              {receipt.manifest.setup.label} {receipt.manifest.version} was
              registered. Connection activation is not yet available for
              external packages.
            </Message>
          )}
          <section
            aria-label="Installed adapters"
            className="onboarding-list adapter-grid"
          >
            {visible.map(({ adapter, package: p }) => (
              <article
                className="onboarding-item"
                key={p?.digest || adapter.id}
              >
                <div>
                  <h2>{adapter.label}</h2>
                  <p className="secondary">{adapter.description}</p>
                  {p && (
                    <>
                      <Chip>Package installed · {p.manifest.version}</Chip>
                      <p className="secondary">
                        This host cannot yet activate external package
                        connections.
                      </p>
                    </>
                  )}
                </div>
                {!p && (
                  <button
                    className="primary"
                    disabled={disabled}
                    aria-label={`Connect with ${adapter.label}`}
                    onClick={() => choose(adapter)}
                  >
                    Connect <Icon name="configure" />
                  </button>
                )}
              </article>
            ))}
            {!matching.length && !packages.loading && (
              <Empty
                title={
                  entries.length
                    ? "No adapters match"
                    : "No installed adapters available"
                }
                action={
                  query ? (
                    <button onClick={() => setQuery("")}>Clear search</button>
                  ) : undefined
                }
              >
                {entries.length
                  ? "Try another name or clear the search."
                  : "Import a compatible package or check the workspace notice."}
              </Empty>
            )}
          </section>
          {matching.length > limit && (
            <nav className="pagination" aria-label="Adapter pages">
              <button disabled={!page} onClick={() => setPage(page - 1)}>
                Previous adapters
              </button>
              <span>
                {page * limit + 1}–
                {Math.min((page + 1) * limit, matching.length)} of{" "}
                {matching.length}
              </span>
              <button
                disabled={(page + 1) * limit >= matching.length}
                onClick={() => setPage(page + 1)}
              >
                Next adapters
              </button>
            </nav>
          )}
        </>
      )}
    </div>
  );
}
