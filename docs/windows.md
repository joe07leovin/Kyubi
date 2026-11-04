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
Set-Location "$HOME\Desktop\Rosettalight"
git pull --ff-only
cargo install --path crates/selvedge-bin --locked --debug --force
selvedge --help
```

Workspace selection is stored in `%APPDATA%\selvedge\active-workspace.json`
(`XDG_CONFIG_HOME` overrides it when explicitly set).

The project toolchain is installed automatically. If Cargo is found but
Selvedge is not, reopen PowerShell or run `& "$HOME\.cargo\bin\selvedge.exe" --help`.

3. Keep demo state outside the checkout, for example
   `$HOME\selvedge-demo`. Use absolute Windows paths in channels.toml;
   TOML literal strings avoid backslash escapes:

```toml
[edge]
id = "windows-demo"
enterprise = "gis"
site = "pbg"
state_dir = 'C:\Users\AnnaKozhushko\selvedge-demo\state'
log_dir = 'C:\Users\AnnaKozhushko\selvedge-demo\state\raw'
```

This is the edge section, not a complete source configuration. Configure your
OPC UA endpoint as usual, then:

```powershell
selvedge workspace use "$HOME\selvedge-demo"
selvedge open
# Browse, choose collection, review mapping, then apply in the TUI.
selvedge run
# Ctrl+C stops gracefully. In another PowerShell window:
selvedge read --last 20
selvedge verify
```

Docker Desktop is needed only if you choose a container-hosted simulator; an
existing OPC UA server needs no Docker. The macOS walkthrough contains shell
commands that require PowerShell equivalents; it is not a Windows script.

Developer checks (Docker fixtures deliberately remain Linux CI coverage):

```powershell
$env:SELVEDGE_SKIP_DOCKER_TESTS = '1'
cargo test --locked -p selvedge-fs -p selvedge-wal -p selvedge-mqtt
cargo test --locked -p selvedge-bin -p selvedge-connectors --lib --bins
```

No ignored tests are enabled by these commands.
