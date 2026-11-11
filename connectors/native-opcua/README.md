# Native source package

This is the executable distribution of Kyubi's native OPC UA adapter. The
package owns protocol, discovery, historical reads and certificate preparation.
The collector supplies neutral settings and channels over the bounded source
contract; it alone owns the WAL and sealing. No write operation is exposed here.

```powershell
cargo build -p kyubi-connectors --bin kyubi-opcua-adapter
.\connectors\native-opcua\package.ps1 -Executable .\target\debug\kyubi-opcua-adapter.exe -Output <new-package-directory>
```

Review/install the resulting directory through `kyubi adapters`, then create a
candidate through `kyubi connections template`. Declarations come from the package
manifest. Package state and PKI live under the selected workspace's
`adapter-data/<package>/<source>`; temporary files use its private `temporary/`
directory. Preparation and trust retain separate exact-review confirmation.
Installation and configuration grant no trust or collection automatically.

Use `kyubi connections prepare <candidate.toml> --id <source>` to list the
package's local preparation actions. Add `--action <declared-action>` to review;
repeat with `--confirm <review-digest>` to authorize that exact action. The
binding covers candidate, workspace, policy, actor and fresh adapter evidence.
An interpreted package also requires explicit `--trust-runtime`. This does not
apply the source candidate or approve a device command.

`kyubi cert create --device <source>` reviews the installed package's declared
new-identity action. Repeat with `--confirm <review-digest>` to create it. Existing
material is refused unless `--replace` is explicitly reviewed and confirmed;
replacement requires the server owner to authorize the new public certificate.
`--days` is bounded by the configured lifetime admission policy. Review binds
the source, workspace revision, actor, lifetime and existing identity evidence.
An interrupted confirmation can have an uncertain outcome: inspect package
receipts and public material before retrying. Identity creation grants no server
trust, runtime activation or command permission.

For configured sources,
`kyubi browse --device <source>` uses the independent Browse capability.
`kyubi mapping export --device <source> --out <new-file.csv>` uses that same
capability for the mapping draft, preserving adapter names, units, ranges and
unreadable-resource reasons. Hints remain suggestions, never approved mappings.
The shared host carries optional normalized discovery hints and omitted-resource
issues alongside each bounded page. Combined channels/issues fit the page limit;
complete frame bytes, continuation and aggregate snapshot admission are enforced.
Discovery scope comes from the package's settings, without native CLI overrides.

For a release repository, use `-DistributionDefault` with a new package directory
inside a fresh repository directory. It writes a pinned `catalog.toml` beside
that directory; existing catalogues are refused. The release packager copies the
whole repository beside Kyubi. The engine contains no list of adapter identities.

`tests/rehearsal.py` runs an explicit disposable Windows fixture using a Python
environment with `tools/batch-demo/requirements.txt`. It verifies normal CLI
install/discover/test/apply/run, graceful shutdown, independently verified sealed
readings and independently paged package history. All fixture state goes to TEMP.
Its loopback server uses explicitly acknowledged unencrypted transport, not
production trust. It does not qualify secured endpoints or hardware.

The package's `rating.toml` supplies its reference rate, warm-up, measurement
window and conditions. Installation requires this declaration for signal
packages. `kyubi_source_process::conformance::exercise` is the unchanged shared
capability/WAL suite; `connectors/tests/conformance.py` installs the fake, Java
and native reference packages and invokes the same runner for all three. The
suite waits for every selected channel before warm-up, measures through durable
append and final drain, and independently reopens the WAL. Fixture request
deadlines are explicit in `testdata/source-conformance.json`; production defaults
are not adjusted to pass the benchmark. This is local reference qualification,
not a guarantee for arbitrary devices, networks or hardware.

Task 004 retires the collector's native configuration and workspace dispatch.
New and existing connection setup use the installed package's independent Setup
session, and the application has no native SDK dependency. The package supports anonymous login and optional `username`/`password` credential
references in its manifest-v2/source-v4 declaration. The host resolves declared
values and delivers them only in private Open; reconnect reuses the captured
snapshot. Transport security is still required for username login. X.509 user
login settings are outside this pass. There is no fallback to the retired configuration.
