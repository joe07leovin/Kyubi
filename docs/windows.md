# Windows setup (PowerShell)

Native Windows support targets Windows 10 version 1607 or later, using the x64
MSVC toolchain. Windows CI enforces the native build and tests. WSL is optional.
Use a local NTFS folder outside OneDrive/SMB shares; WAL files and mapping
revisions use the same format on Windows, Linux and macOS. Production power-loss
qualification is still pending; see [ADR 0021](adr/0021-native-windows-storage.md).

1. Install Rust using [rustup](https://rustup.rs/). Select the MSVC toolchain
   and install the Visual Studio C++ Build Tools and Windows SDK when prompted.
   Reopen PowerShell so Cargo's bin directory is on PATH.
2. In your existing checkout:

```powershell
cargo install --path crates/kyubi-bin --locked --debug --force
kyubi --help
```

Workspace selection is stored in `%APPDATA%\kyubi\active-workspace.json`
(`XDG_CONFIG_HOME` overrides it when explicitly set).

For an existing workspace, run `kyubi workspace use <workspace-directory>`
again and update launch scripts and secret references to the `KYUBI_*`
environment variables. Keep the configured state and log directories to
continue from the existing WAL. If you use the simulator gateway, update
clients and broker ACLs to the `kyubi-command/` and `kyubi-result/` topics.
Review OPC UA certificate trust if your deployment uses the generated
`urn:kyubi:` application URI.

The project toolchain is installed automatically. If Cargo is found but
Kyubi is not, reopen PowerShell or run `& "$HOME\.cargo\bin\kyubi.exe" --help`.

3. Keep demo state outside the checkout, for example
   `$HOME\kyubi-demo`. Use absolute Windows paths in channels.toml;
   TOML literal strings avoid backslash escapes:

```toml
[edge]
id = "windows-demo"
state_dir = 'C:\Users\AnnaKozhushko\kyubi-demo\state'
log_dir = 'C:\Users\AnnaKozhushko\kyubi-demo\state\raw'

# Optional: select this only when it matches your organisation's schema.
[context]
directory = 'C:\Users\AnnaKozhushko\kyubi-demo\context\schema'
packs = ["isa95"]
[context.defaults]
enterprise = "gis"
site = "pbg"

# Optional, independent selection of unapproved naming suggestions.
[naming]
directory = 'C:\Users\AnnaKozhushko\kyubi-demo\context\naming'
packs = ["industrial"]
```

Omit `[context]` to keep exact source addresses. To use the example hierarchy,
copy the checkout's `context/schema` folder to the configured directory first.
A company schema is another TOML pack in that directory, selected by its declared ID.
Copy context/naming to its configured directory to enable the optional naming selection.
Omit [naming] to propose no names; connecting a source does not approve suggestions.

This is the collector configuration, not a complete source configuration. Install the
reviewed source package, then create a pinned candidate with `kyubi connections
template <new-file> --adapter <installed-id> --version <version> --id <source>`.
Complete its declared settings and use `connections review`, `test` and explicitly
confirmed `apply`. See [adapter setup](adapter-connection-setup.md). Then:

```powershell
kyubi workspace use "$HOME\kyubi-demo"
kyubi open
# Existing connection workspace; web has been removed.
kyubi run
# Ctrl+C stops gracefully. In another PowerShell window:
kyubi read --last 20
kyubi verify
```

Docker Desktop is needed only if you choose a container-hosted simulator; an
existing OPC UA server needs no Docker. The macOS walkthrough contains shell
commands that require PowerShell equivalents; it is not a Windows script.

Developer checks (Docker fixtures deliberately remain Linux CI coverage):

```powershell
$env:KYUBI_SKIP_DOCKER_TESTS = '1'
cargo test --locked -p kyubi-fs -p kyubi-wal -p kyubi-mqtt
cargo test --locked -p kyubi-bin -p kyubi-connectors --lib --bins
```

No ignored tests are enabled by these commands.

## Publishing operating settings

In `kyubi open`, F1 **Shift+P** opens declared component settings. Select
**Kokonoe MQTT operating settings**, edit values, press Enter to check, then
Ctrl+R to review and `y` to confirm. Ctrl+D shows full field help. Disabled
publishing reports validation only; an enabled publisher tests a temporary clean
broker session without publishing data or disturbing the live clients.

The equivalent settings-file workflow is:

```powershell
kyubi workspace settings list
kyubi workspace settings export --owner kyubi-mqtt-native --out publishing.toml
# Edit publishing.toml, then preview the exact candidate.
kyubi workspace settings apply publishing.toml
# Repeat with --confirm followed by the printed settings-review digest.
```

The export must use a new file. Its schema and workspace revision bindings reject
stale edits, and confirmation binds the exact submitted bytes. File and TUI use
the same declared validation and immutable collection revision action. The
original channels.toml stays unchanged; a reviewed component override takes
precedence over its bound base settings. Review restoring the base values to
remove that override. Legacy `[kokonoe]` tuning scalars remain supported; use either
those scalars or `[kokonoe.tuning]`, not both. Partial tuning tables inherit the
adapter's declared defaults; exported candidates contain every field.

Values are captured per worker, with no per-reading settings-file/database reads.
Saving requests a revision; the running collector validates it and audits
activation or rejection before replacing publishing workers. Inspect activation
status separately from broker acknowledgements. WAL, position and bdSeq formats
are unchanged. This configures the registered native publisher; it does not
install an adapter package or configure brokers, credentials, trust or PLC writes.
Persistent sessions are currently supported for the JSON face only; Sparkplug's
existing bdSeq/rebirth profile requires a clean session.

## Developer GitHub SSH recovery

If pushes report `Permission denied (publickey)` after a restart, first check
`Get-Service ssh-agent` and `ssh-add -l`. A stopped Windows agent can make an
already registered key unavailable. Start it with `Start-Service ssh-agent` in
a shell permitted to control that service, then verify authentication with:

```powershell
& "$env:WINDIR\System32\OpenSSH\ssh.exe" -T -p 443 git@ssh.github.com
```

GitHub's successful greeting exits with status 1 because it provides no shell.
Do not paste passphrases or private keys into chat. Starting the agent can restore
an identity previously provisioned there; if it has no identities, unlock your
existing key locally with `ssh-add "$HOME\.ssh\id_ed25519"`.

This checkout uses Windows OpenSSH through its repository-local core.sshCommand.
An environment override containing only `ssh` may instead select Git's bundled
binary, which cannot use the Windows agent. Remove that override or name the
Windows executable explicitly; do not replace or regenerate the registered key.
Automatic agent startup requires Windows administrator rights. An administrator
can set `Set-Service ssh-agent -StartupType Automatic`; otherwise check/start the
service again after reboot. No automatic-start change is implied by a successful
push. This affects developer Git access, not the portable collector runtime.

## Existing business preview input

The transitional business preview launched from Configure (Shift+B) reads
`business-preview.toml` beside `channels.toml`. Its launch/profile/delivery values
remain file-owned; this is not the future generic business-connection wizard.
The file must be a regular UTF-8 file within `runtime.runtime_input_max_bytes`,
using the existing Settings file/F1 policy editor to review that input budget.
The budget is captured when preview/delivery starts; no per-record read is added.
A corrupt supplied settings database fails visibly rather than reverting to the
bootstrap budget. Parser errors show a location without copying submitted values
into the screen. Correct the file and retry; failed input does not launch a
connector, approve delivery or alter pending outbox/WAL data. Delivery continues
to require the exact settings/profile review, as before.

## Operator and administration paths

```mermaid
flowchart LR
    CLI["CLI: administration, file candidates, recovery"] --> APP["Existing Rust configuration and read actions"]
    APP --> STATE["Existing settings, revision bundles and WAL"]
    OLD["Retained TUI; new feature development frozen"] --> APP
```

These paths preserve the existing state directory and review/activation separation.
This is not a claim that every planned workflow is already implemented. Diagram
structure checked; rendered preview not inspected.
