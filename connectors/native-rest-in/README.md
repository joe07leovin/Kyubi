# REST JSON polling in

Read-only HTTP GET snapshots with one JSON value per explicitly declared RFC 6901
pointer. The existing bounded HTTP read transport and strict JSON projection are
reused; no new HTTP client, JSON parser or engine dispatch is introduced.

Use an HTTPS base URL ending in `/` and a relative unescaped `resource` path.
An explicit fixture option permits HTTP only on numeric loopback addresses. Queries,
credentials in URLs, traversal, automatic retries and redirects are not accepted.
Optional bearer credentials are host-resolved `env:NAME` references.

`paths` is a JSON array of unique pointers, such as `["/temperature", "/pressure"]`.
The empty pointer selects the whole document and browses as the nonempty `$` address.
Each reading has encoding `json` and retains the selected JSON type. JSON formatting
may be normalized by the shared projection. Set `timestamp` to the pointer to an
integer Unix-milliseconds field if one exists; otherwise source time is unavailable.
Missing paths, duplicate JSON keys, malformed bodies, bad timestamps, HTTP errors,
timeouts and exceeded byte budgets are explicit failed polls, producing host-owned
loss evidence rather than fabricated values or empty successes.

One GET supplies a whole selected snapshot. Bounded Read replies drain that same
snapshot before making the next GET, retaining its source time across pages. A
value that does not fit a reply remains pending; it is never discarded to fit.
StopIntake drains pending values and stops new GETs. This is a current-value source,
not a consuming queue: it has no row offset and does not claim complete observation
of changes between polls. No application release is announced by this GET exchange;
operator output reports the version as not announced.

Budgets live in `policy.toml`. See `docs/tutorials/adapter-native-rest-in.md` for an
owned loopback walkthrough and the unchanged installed source/WAL/outage suite.

## Generic profile

This folder is data for `native-http-json`; the old `native-rest-in` executable is
only a compatibility launcher. The single shared implementation is
`kyubi-http-json-reader`, extracted from the business lane's existing reader.
`profile.toml` declares metadata, bounds, credentials and headers. Another profile
requires data only, with no engine edit. See the generic reader's README for exact
packaging commands and captured profile inventory. The business lane should adopt
this shared crate while retaining its collection CLI; no shared source lifecycle
was consolidated across branches in this audit.

Package setup, policy, versions, rating and profiles now use the standard reviewed runtime data API. Inventory each replacement file with its exact byte count and SHA-256, map its logical key (`setup.toml`, `policy.toml`, `versions.toml`, `rating.toml` or `profile.toml`) under `[data]` in `adapter.toml`, then review/install. Missing replacements use compiled defaults; malformed or changed reviewed bytes fail closed. `--profile PATH` is a metadata/package assembly input, not a second runtime loader. SQL captures that default in `--profile-data`; HTTP inventories `profile.toml` and uses the host-pinned document at runtime. CSV inputs remain watched source data, separate from package configuration. The SQL/CSV rule remains: may repeat after a crash, never skips; the source contract still has no sealed-through acknowledgement.
