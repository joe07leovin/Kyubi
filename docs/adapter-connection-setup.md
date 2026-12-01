# Adapter-driven connection setup

Every source is an installed, versioned package. Kyubi owns supervision, bounded
queues, revision approval and the sealed log. A package owns its protocol,
addresses, device security, discovery, history and local preparation. The shared
application never interprets adapter-owned settings or address syntax.

## Peer versions and destination representations

The existing `adapter.toml` manifest has optional `compatibility.speaks` entries:
an opaque `label`, either exact `accepted` tokens or inclusive dotted-numeric
`minimum`/`maximum` bounds. `compatibility.serves` lists supported `level`/`shape`
pairs. A destination's `protocol_level` and `payload_shape` setup choices come
from those pairs; an undeclared combination is refused. Package review/install
refuses a new version that removes a previously declared representation.

After Open, a declared source receives `operation: {"kind":"peer_versions"}`;
its result is `{"kind":"peer_versions","versions":[{"label":"...","version":"..."}]}`.
A sink receives `operation: {"op":"peer_versions"}` and returns an outcome with
`result: "peer_versions"` and the same `versions` array. Existing correlation,
wire versions, budgets and credential rules still apply. Legacy declarations
without version metadata receive no additional query.

Only report a version actually announced or confirmed by negotiation. Use
`"version": null` when no version is announced; fixed wire standards and library
release numbers are not peer announcements. The host checks reported values
against the manifest before admitting data. A mismatch is a terminal refusal
with both reported and supported versions. `status` (including JSON) and text
`read` expose sampled peer evidence; this cache is not sealed historical proof.

## Install and configure

1. Review a package directory with `kyubi adapters review <directory> --json`.
   Review its publisher, manifest, executable/runtime and artifact hashes.
2. Install that exact reviewed package with `kyubi adapters install <directory>
   --confirm <digest> --trust-code`. Installation alone does not connect a source,
   establish device trust, enable collection or grant device writes.
3. In Configure, choose Add connection and the installed package version. Enter a
   unique connection ID, a reviewed runtime profile when required, and the
   package's declared fields. Different versions are separate pinned choices.
   Runtime packages require a registered executable/fingerprint/invocation;
   use the CLI template workflow below to register one. A missing runtime cannot
   fall back to an ambient interpreter or an in-process driver.
4. Test uses an independently owned Setup session. Its report says what the
   adapter actually validated. Static validation is not live-device evidence.
5. Review and confirm the exact tested draft. Changing values, owner, runtime,
   policy, configuration or revision invalidates approval. The existing revision
   transaction seals its configuration audit; saving is not runtime activation.
6. Browse the new connection, choose channels, review mapping/collection and apply.
   A new connection has no selected channels. Selecting channels never grants
   trust, mapping approval or write permission automatically.

All settings come from declarations. Basic/advanced presentation, field help,
choices, defaults and bounds use the common form. Host connection/runtime fields
are separate from adapter-owned values; only the package values cross Setup.
Credentials are references, never entered as secret values in drafts or reports.

## Equivalent CLI

```text
kyubi adapters list --json
kyubi connections template candidate.toml --adapter <id> --version <version> --id <source>
# Runtime packages also need --program <reviewed-runtime-executable>.
# Complete the generated runtime invocation and adapter-declared settings.
kyubi connections review candidate.toml
kyubi connections test candidate.toml
kyubi connections discover candidate.toml --id <source>
kyubi connections apply candidate.toml --confirm <review-digest>
```

Interpreted-package execution requires the explicit `--trust-runtime` option on
commands that execute it. Review current command help before running the fixture.
Template files are inactive, bounded, protected and create-new; they are not a
second live configuration store. File review binds exact submitted bytes, pins,
workspace and policy. The installed package is the only execution path.

Metadata-only preflight is separately available through `kyubi adapter-settings
list`, `template` and `review`. Arbitrary declaration files do not install code.

## Preparation and device trust

The same Setup port supplies explicitly declared local actions. Review and
confirmation are separate and bind actor, connection, settings, policy, package
pin and fresh adapter evidence. Adapter-specific security semantics stay in the
package. Preparation invalidates prior validation and does not apply configuration.
A lost confirmation response is possibly completed, never automatically retried:
inspect the package's receipts and public material before another approval.

```text
kyubi connections prepare candidate.toml --id <source>
kyubi connections prepare candidate.toml --id <source> --action <declared-action>
# Repeat with --confirm <review-digest> only after independently reviewing evidence.
```

For the native package's certificate and simulator instructions, see
[the package walkthrough](../connectors/native-opcua/README.md). Its private
protocol configuration is not a collector configuration section. Other packages
supply their own security profiles; no shared vendor dispatcher is involved.

## Existing connections and channels

Existing connection and retained-channel editors obtain their declarations and
owned Setup sessions from the exact installed package/runtime pin. Per-channel
settings have an independent declaration; unknown fields and ambiguous ownership
are refused. Opaque read options survive deselection and browsing. Editing a
disabled source does not enable it. Connection edits preserve other sources and
runtimes; changed connection settings invalidate that source's old discovery
inventory without discarding mapping answers.

A reviewed bundle retains `source_catalog` separately from selected `channels`.
Aggregate inventory is bounded by `admission.max_capacity`; selected channels
obey the connection's delivery budget. Even disabled catalogue entries are
validated against the owning package. Policy writers and settings commits share
the workspace lock, with policy rechecked before staging/sealing the proposal.
Pending drafts are preserved and must be applied first. An already-applied draft
may rebase reviewed read-option changes, never silently merge pending edits.

## Discovery and activation evidence

`kyubi browse --device <source>`, mapping export and workspace browsing use the
same independently owned Browse capability. Bounded paging retains names, units,
ranges, omitted resources and incomplete-coverage evidence. Refresh preserves
engineer edits, exact options and collection choices. Cancellation, timeout,
changed representation, failed close or stale configuration leave the previous
draft intact. An unreadable resource is never invented as a readable channel.

Configuration audit, collector activation, source health and publisher
acknowledgements are different evidence. Check each separately. The collector
owns the WAL; neither installation, discovery nor local preparation opens it.
Command writes continue through the separate gateway, with separate approval,
visible uncertainty and independent readback.

## Describing a whole site to Ask

In set-up, a paragraph can propose a site name, a template, a schema and installed adapters by
id (`/v1/set-up/ask/site`). The engine issues the Ask job and keeps its proposal. A person then
applies each edit through the usual review and apply, naming the job in the review's `ask`
field. The engine refuses a job it did not issue or that belongs to another person, an edit the
proposal does not contain, and an edit already applied from that job. Only then does it mark the
step "from Ask" in the draft, until a person checks it; a client cannot mark an edit itself.
