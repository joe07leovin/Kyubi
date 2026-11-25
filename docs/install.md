# Install Kyubi from a release package

To run Kyubi as a service that starts with the machine, use the installer for your system
instead of the archive: `Kyubi-Setup-<profile>-<version>.exe` (Windows), the `.deb` or `.rpm`
(Linux, systemd), the container image with its Podman Quadlet unit, or the Helm chart. Each
keeps the program, the data and the settings in separate folders, so an upgrade or an
uninstall never touches the sealed log. Step by step: docs/tutorials/032-install-as-a-service.md.

To reset a Windows test box, uninstall with `"C:\Program Files\Kyubi\Uninstall.exe" /S /DELETEDATA`
(or answer Yes to "Also delete Kyubi's data"): it stops the service, takes the folders over for
the administrators and deletes them, secrets included, listing any file it could not delete.
Deleting `C:\ProgramData\Kyubi` by hand is refused, as `data\secrets` belongs to the service.

To run it by hand from the archive instead, download the archive for your operating system and its SHA-256 file. Compare
the archive hash with the first field in the checksum file before extracting.

- Windows x64: use `Get-FileHash .\kyubi-windows-x64.zip -Algorithm SHA256`.
  Extract to a dedicated directory, for example `%LOCALAPPDATA%\Kyubi\bin`.
  Add that directory to your user Path in Windows Environment Variables and
  open a new terminal.
- Linux: choose the x64 or ARM64 archive for your host. Run `sha256sum -c`
  with the matching checksum file.
- macOS: choose the ARM64 archive on Apple Silicon. Run `shasum -a 256 -c`
  with the matching checksum file.

On Linux and macOS, extract into a dedicated directory, for example
`~/.local/bin/kyubi-release`, and add that directory to your shell's PATH.

Run `kyubi --version`, then `kyubi open`. Keep workspace configuration,
credentials, and WAL directories outside the installation directory. To
upgrade, stop Kyubi and replace the installation directory with the contents
of the new archive. Keep `adapters/` beside the executable. Reopen the existing
workspace and verify its WAL.

The release contains the collector and a pinned `adapters/catalog.toml`
repository. Creating or selecting a workspace installs those default packages
through the normal package repository, without executing a driver, opening a
source, approving certificates or granting writes. Exact files and manifest pins
are rechecked; a corrupt supplied catalogue fails visibly. Additional adapters
still require explicit review and local-code trust. The catalogue is integrity
metadata within the trusted distribution, not an independent publisher signature.

A bare binary from `cargo install` does not include this repository; use the
release packaging tool or explicitly install locally built adapter packages.
Demo services and the optional command gateway are installed separately.
