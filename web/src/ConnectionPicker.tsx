import { useState } from "react";
import { Icon } from "./icons";
export default function ConnectionPicker({
  label,
  value,
  change,
  items,
  limit,
  allowUnknown = false,
}: {
  label: string;
  value: string;
  change: (value: string) => void;
  items: string[];
  limit: number;
  allowUnknown?: boolean;
}) {
  const [query, setQuery] = useState("");
  const matches = items.filter((item) =>
    item.toLocaleLowerCase().includes(query.toLocaleLowerCase()),
  );
  return (
    <details className="connection-picker">
      <summary aria-label={label}>
        <Icon name="filter" />
        <span title={value || "All connections"}>
          {value || "All connections"}
        </span>
      </summary>
      <div className="picker-popup">
        <label>
          Find connection
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            type="search"
          />
        </label>
        <button
          onClick={(e) => {
            change("");
            e.currentTarget.closest("details")?.removeAttribute("open");
          }}
        >
          All connections
        </button>
        {allowUnknown && query && !items.includes(query) && (
          <button
            onClick={(e) => {
              change(query);
              e.currentTarget.closest("details")?.removeAttribute("open");
            }}
          >
            Use exact ID: {query}
          </button>
        )}
        {matches.slice(0, limit).map((item) => (
          <button
            key={item}
            aria-pressed={item === value}
            onClick={(e) => {
              change(item);
              e.currentTarget.closest("details")?.removeAttribute("open");
            }}
          >
            {item}
          </button>
        ))}
        {matches.length > limit && (
          <p className="secondary">
            Showing {limit} of {matches.length}. Refine the search.
          </p>
        )}
        {!matches.length && <p>No matching connection</p>}
      </div>
    </details>
  );
}
