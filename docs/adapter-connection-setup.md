# Adapter-driven connection setup

The shared Configure screen consumes installed adapter declarations from
`WorkspaceIo`, without protocol enums, vendor field names or vendor dispatch in
its renderer/controller. Each declaration provides stable adapter/field IDs,
labels, help, required settings and explicit byte limits. Settings use machine
keys, independent of display order. Credentials must be references, never secret
values in setup drafts or reports. The draft's Debug representation omits values.

The application port owns test, structured test completion, review and confirm.
It must enforce supported capabilities, bounded network work, exact tested
settings, stale-edit protection and activation safety independently of UI checks.
Declarations confer no network/write permission and do not load executable code.
This is an internal Rust setup contract, not yet an external plugin manifest or
installation protocol. Extend the existing versioned plugin boundary separately
when exposing metadata across processes.

## Current implementation and operation

In F1 Configure, Shift+A opens Installed adapters in the production backend.
Select an adapter with arrows and Enter; use Tab between its declared settings.
Enter tests the connection. Ctrl+R saves/reviews the exact tested proposal;
only y on that review calls confirmation. Editing a setting invalidates the
successful test. Required values, bounded Unicode input, ambiguous declarations
and unknown settings fail closed. Errors remain visible without altering mapping
drafts. Esc returns to the picker/form; leaving a running test does not activate
anything, and its bounded worker finishes in the background.

The form uses shared theme colours (success, warning, failure), labelled field
tables, selected-row scrolling, progress and review states. Colours have text
equivalents and no icon/font dependency. Labels/help/input limits for the current
OPC UA registration live in `crates/kyubi-bin/assets/opcua-setup.toml`.
Existing WorkspaceIo implementors without a setup registration retain the legacy
preview path for compatibility.

Only OPC UA setup is registered in production so far. It requires
sign-and-encrypt, anonymous login and an existing client identity with explicit
server certificate trust. Established workspaces now add connections through the
existing combined mapping/collection revision transaction. The original config,
mapping bytes and existing collection are preserved. New connections remain
uncollected until signals are browsed, selected and applied. The old
preconfigured openMAINT preview remains on Shift+B; it is not generic setup.
No generic business adapter is advertised as installed before its runtime works.

## Verification and remaining acceptance

The normal Shell/Configure test path registers an independent business fixture
with tenant settings rather than OPC UA fields. It exercises selection, required
validation, progress, structured results, explicit review/confirmation, edit
invalidation, Unicode input bounds, duplicate registrations and small-terminal
rendering without adding a vendor branch to the TUI. This fixture proves the
presentation boundary, not a live CRM connection. Backend tests retain the
existing proposal/binding checks and verify declared settings cannot bypass them.

An optional `opcua_connections` field extends collection v1; absent/empty fields
preserve old serialization. New additions are included in the existing complete
revision digest and crash-recovery marker, with the existing actor/audit record.
They cannot replace base connections or weaken sign-and-encrypt. Older binaries
that do not understand additions fail closed; do not downgrade such workspaces.
An already-applied retained draft can refresh across empty additions only when
its mapping and prior collection still match. Unresolved edits stay intact and
block setup review. No retained draft file is deleted by adding a connection.

The Windows live rehearsal explicitly set `KYUBI_TEST_OPCUA_SETUP_ENDPOINT` and
`KYUBI_TEST_OPCUA_SETUP_CERT` to a disposable simulator with a matching localhost
certificate. It exercised the production setup backend's bounded test, proposal,
review, confirmation, reopen, browse and collection apply, then obtained a real
reading through the normal source adapter, sealed it in a disposable WAL and
verified the WAL. Without both settings that optional case does not run. The old
demo's container-hostname certificate correctly failed localhost validation;
the rehearsal did not disable checks or change its certificate.

Complete next: a native generic HTTP/JSON registration with explicit
authentication references, resource/identity selection, collection lifecycle and
durable delivery. Qualify both from the actual TUI with disposable sources,
restart/reopen, ongoing reads and WAL evidence before calling Add connection
complete. Vendor metadata and openMAINT must use the same workflow. Manual
native-terminal interaction and running-collector live handover are separate
from the setup-backend/source rehearsal and render tests.
