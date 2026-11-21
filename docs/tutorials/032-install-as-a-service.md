# Install Kyubi as a service

Installing Kyubi is like installing a boiler rather than lighting a camping stove: it goes in once,
starts by itself every morning, and its fuel tank (the sealed log) is a separate tank that a new
boiler never empties. The program lives in one folder, the data in another, the settings in a
third. An upgrade or an uninstall replaces the program and leaves the data alone.

| Machine | You get | Runs as |
|---|---|---|
| Windows | `Kyubi-Setup-<profile>-<version>.exe` | the Windows service `kyubi` |
| Ubuntu, Debian | `kyubi-<profile>_<version>_amd64.deb` | the systemd service `kyubi` |
| RHEL, Fedora | `kyubi-<profile>-<version>.x86_64.rpm` | the systemd service `kyubi` |
| Docker, Podman | an image, plus a Quadlet unit | a container |
| Kubernetes | a Helm chart | a StatefulSet with one data volume |

Places: program `/usr/lib/kyubi` (Windows `C:\Program Files\Kyubi`), data `/var/lib/kyubi`
(`C:\ProgramData\Kyubi\data`), settings `/etc/kyubi` (`C:\ProgramData\Kyubi\config`).

## Try it on Linux (a disposable machine, with Podman)

The Linux release is linked against an old C library (glibc 2.28), so one build runs on RHEL 8,
Ubuntu 20.04 and everything newer. Zig does the linking. Install it once:

```sh
python3 -m pip install --user ziglang==0.13.0
cargo install --locked cargo-zigbuild --version 0.24.1
```

Build the edge profile and the packages from it, from the repository root:

```sh
TARGET=$(python3 tools/package_install.py target --arch x64)     # x86_64-unknown-linux-gnu.2.28
cargo zigbuild --locked --release -p kyubi-bin --no-default-features --bin kyubi --target $TARGET
cargo zigbuild --locked --release -p native-http-in --target $TARGET
cargo build --locked -p native-http-in
mkdir -p build/rel/adapters && cp target/x86_64-unknown-linux-gnu/release/kyubi docs/install.md build/rel/
tar -czf build/kyubi-edge-linux-x64.tar.gz -C build/rel .
python3 tools/package_install.py linux --archive build/kyubi-edge-linux-x64.tar.gz --profile edge --version 0.1.0 --out build/dist
```

The last command ends with:

```text
needs glibc 2.28 or newer
kyubi-edge_0.1.0_amd64.deb  5449732 bytes
kyubi-edge-0.1.0.x86_64.rpm  7994661 bytes
```

(sizes differ a little by build). Now install them on throw-away machines that boot systemd:
RHEL 8 and Ubuntu 20.04, the oldest we support, get the whole service tested (readings from the
HTTP simulator, stop, kill, reboot, a missing log folder, remove); RHEL 10 and Ubuntu 24.04 get
install and remove:

```sh
sudo python3 packaging/tests/linux_check.py --archive build/kyubi-edge-linux-x64.tar.gz \
    --adapter target/x86_64-unknown-linux-gnu/release/native-http-in
```

Each step prints `ok` and its time; the run ends with:

```text
ok  kill hard, started again by systemd (Ubuntu 20.04, .deb)  16.2 s
    sealed 1..64 across the reboot, no gap, log verifies
ok  reboot: the service comes back (Ubuntu 20.04, .deb)  3.6 s
    refused: AssertPathIsDirectory=/var/lib/kyubi/raw was not met
ok  missing log folder: no start, no new log, says why (Ubuntu 20.04, .deb)  1.6 s
ok  remove keeps the data (Ubuntu 20.04, .deb)  1.3 s
ok  install (RHEL 10, .rpm)  3.0 s
ok  remove keeps the data (RHEL 10, .rpm)  1.4 s
ok  install (Ubuntu 24.04, .deb)  2.3 s
ok  remove keeps the data (Ubuntu 24.04, .deb)  1.4 s
LINUX CHECK PASSED
```

The container, its Quadlet unit and the Helm chart the same way:

```sh
sudo python3 packaging/tests/container_check.py --archive build/kyubi-edge-linux-x64.tar.gz --profile edge
```

ends with `CONTAINER CHECK PASSED`.

On a real Linux box: `sudo apt install ./kyubi-edge_0.1.0_amd64.deb` prints
`Kyubi installed. Settings: /etc/kyubi/kyubi.toml, data: /var/lib/kyubi.` and
`Set up a source, then: systemctl start kyubi`. Run Kyubi commands as its own account:
`sudo -u kyubi kyubi --config /etc/kyubi/kyubi.toml connections --help`.

## Try it on Windows (a disposable machine or VM, PowerShell as administrator)

```powershell
winget install NSIS.NSIS
python tools/profile.py build edge -- --release
cargo build --locked -p native-http-in
New-Item -ItemType Directory build\win\adapters -Force; Copy-Item target\release\kyubi.exe, docs\install.md build\win\
python tools/package_install.py windows --folder build\win --profile edge --version 0.1.0 --out build\dist --makensis "${env:ProgramFiles(x86)}\NSIS\makensis.exe"
python packaging\tests\windows_check.py --installer build\dist\Kyubi-Setup-edge-0.1.0.exe
```

The installer is built as `Kyubi-Setup-edge-0.1.0.exe`; the check ends with `WINDOWS CHECK PASSED`.
By hand: run the installer, set up a source, then `sc start kyubi`; `kyubi service status` shows
`Service kyubi: Running, process <n>`. Kyubi's own output is in `C:\ProgramData\Kyubi\logs\kyubi.log`.

## When it goes wrong

- `systemctl start kyubi` fails and `systemctl status kyubi` says
  `AssertPathIsDirectory=/var/lib/kyubi/raw was not met`: the data disk did not mount or the log
  folder was moved. Kyubi refuses to start a new log elsewhere; mount the disk or move it back.
- `Start request repeated too quickly`: the service failed 5 times in 10 minutes and systemd
  stopped trying. Read `journalctl -u kyubi`, fix the cause, then `systemctl reset-failed kyubi`.
- The log refuses its folder (`... is on overlay, which is not trusted with durability`): the data
  folder is on a container's own file system or in memory. Give it a real disk (a volume).
- `glibc >= 2.28 is needed` (rpm) or `libc6 (>= 2.28)` (apt): the system is older than RHEL 8 or
  Debian 10. The package refuses rather than installing a service that cannot start.
- `package_install: the program needs glibc 2.39, newer than the baseline 2.28`: the program was
  built with plain `cargo build` on a new system. Build it with `cargo zigbuild` as above.
- `kyubi service ...` on Linux answers that the service is the systemd unit: use `systemctl`.
- Uninstalling keeps `/var/lib/kyubi`, `/etc/kyubi` and `/var/log/kyubi` (Windows: the three
  `C:\ProgramData\Kyubi` folders, unless you answer Yes when asked). Delete them by hand only when
  the sealed log is no longer needed.
