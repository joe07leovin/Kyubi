import { useState } from "react";
import type { Adapter } from "./types";
import { request } from "./api";
import { Loading, Message, Chip } from "./components";

export type InstalledPackage = {
  digest: string;
  bytes: number;
  manifest: {
    id: string;
    version: string;
    publisher: string;
    contract: string;
    protocols: string[];
    capabilities: string[];
    setup: Adapter;
    entry: { kind: string; runtime?: string; artifact: string };
  };
};
type Review = { package: InstalledPackage; expected: string; review: string };

/** Installs reviewed local code; it never claims device connectivity or write permission. */
export default function PackageImport({
  close,
  installed,
  disabled,
}: {
  close: () => void;
  installed: (value: InstalledPackage) => void;
  disabled: boolean;
}) {
  const [source, setSource] = useState("");
  const [review, setReview] = useState<Review>();
  const [trusted, setTrusted] = useState(false);
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  async function inspect() {
    setReview(undefined);
    setTrusted(false);
    setError("");
    setBusy("Checking package inventory…");
    try {
      setReview(await request<Review>("package_review", { source }));
    } catch (failure) {
      setError(
        failure instanceof Error ? failure.message : "Package review failed",
      );
    } finally {
      setBusy("");
    }
  }
  async function install() {
    if (!review) return;
    setError("");
    setBusy("Installing the reviewed package…");
    try {
      installed(
        await request<InstalledPackage>("package_install", {
          review: review.review,
          trustCode: trusted,
        }),
      );
    } catch (failure) {
      setError(
        failure instanceof Error
          ? failure.message
          : "Inspect the installation before retrying",
      );
    } finally {
      setBusy("");
    }
  }
  async function cancel() {
    setError("");
    setBusy("Closing package review…");
    try {
      await request("package_cancel");
      close();
    } catch (failure) {
      setError(
        failure instanceof Error
          ? failure.message
          : "Could not close package review",
      );
    } finally {
      setBusy("");
    }
  }
  return (
    <section className="package-import" aria-label="Import adapter package">
      <header className="section-title">
        <h2>Import a package</h2>
        <button disabled={!!busy} onClick={() => void cancel()}>
          Back to adapters
        </button>
      </header>
      <p className="secondary">
        Choose a package directory on the computer running Kyubi. It must
        contain an adapter.toml manifest and its declared files.
      </p>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void inspect();
        }}
      >
        <label>
          Package directory
          <input
            autoFocus
            value={source}
            disabled={!!busy || disabled}
            onChange={(event) => {
              setSource(event.target.value);
              setReview(undefined);
              setTrusted(false);
            }}
            placeholder="Absolute path to the package directory"
            required
          />
        </label>
        <button
          className="primary"
          disabled={!source.trim() || !!busy || disabled}
        >
          Review package
        </button>
      </form>
      {busy && <Loading>{busy}</Loading>}
      {error && (
        <Message error expanded>
          {error}
        </Message>
      )}
      {review && (
        <section
          className="package-review"
          aria-label="Review package code trust"
        >
          <h3>
            {review.package.manifest.setup.label}{" "}
            <Chip>{review.package.manifest.version}</Chip>
          </h3>
          <dl>
            <dt>Publisher</dt>
            <dd>
              {review.package.manifest.publisher} · not independently
              authenticated
            </dd>
            <dt>Protocols</dt>
            <dd>{review.package.manifest.protocols.join(", ")}</dd>
            <dt>Capabilities</dt>
            <dd>{review.package.manifest.capabilities.join(", ")}</dd>
            <dt>Runtime requirement</dt>
            <dd>
              {review.package.manifest.entry.runtime || "Native executable"}
            </dd>
            <dt>Manifest SHA-256</dt>
            <dd className="package-digest">{review.package.digest}</dd>
          </dl>
          <p>
            Installing trusts code on this computer. A matching hash checks
            integrity; it does not establish the publisher’s identity.
            Installation does not grant device access or writes.
          </p>
          <label className="check-label">
            <input
              type="checkbox"
              checked={trusted}
              disabled={!!busy || disabled}
              onChange={(event) => setTrusted(event.target.checked)}
            />
            I trust this package’s code and want to install these exact files.
          </label>
          <button
            className="primary"
            disabled={!trusted || !!busy || disabled}
            onClick={() => void install()}
          >
            Install reviewed package
          </button>
        </section>
      )}
    </section>
  );
}
