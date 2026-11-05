# Install Kyubi from a release package

Download the archive for your operating system and its SHA-256 file. Compare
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
upgrade, stop Kyubi and replace the installed executable with the executable
from the new archive. Reopen the existing workspace and verify its WAL.

The collector package contains Kyubi only. Demo services and the optional
command gateway are installed separately.
