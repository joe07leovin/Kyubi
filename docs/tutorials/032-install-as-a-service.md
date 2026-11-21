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

Build the edge profile and the packages from it, from the repository root:

```sh
python3 tools/profile.py build edge -- --release
cargo build --locked -p native-http-in
mkdir -p build/rel/adapters && cp target/release/kyubi docs/install.md build/rel/
tar -czf build/kyubi-edge-linux-x64.tar.gz -C build/rel .
python3 tools/package_install.py linux --archive build/kyubi-edge-linux-x64.tar.gz --profile edge --version 0.1.0 --out build/dist
```

The last command ends with:

```text
kyubi-edge_0.1.0_amd64.deb  6140320 bytes
kyubi-edge-0.1.0.x86_64.rpm  9012980 bytes
```

(sizes differ a little by build). Now install them on throw-away machines that boot systemd, feed
the service readings from the HTTP simulator, stop it, kill it, reboot it and remove it:

```sh
sudo python3 packaging/tests/linux_check.py --archive build/kyubi-edge-linux-x64.tar.gz --profile edge
```

Each step prints `ok` and its time; the run ends with:

```text
ok  stop while readings arrive  0.7 s
    sealed 1..51, no gap, log verifies
ok  kill hard, started again by systemd  16.0 s
ok  reboot: the service comes back  4.9 s
    refused: AssertPathIsDirectory=/var/lib/kyubi/raw was not met
ok  remove and purge keep the data  1.4 s
ok  install (.rpm, RHEL 10)  2.0 s
    refused: glibc >= 2.39 is needed by kyubi-0.1.0-1.x86_64
ok  too old a system (RHEL 9) is refused with its reason  0.3 s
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
- `glibc >= 2.39 is needed` (rpm) or `libc6 (>= 2.39)` (apt): the system's C library is older than
  the program needs (RHEL 9, Debian 12). Use a newer system; the package refuses rather than
  installing a service that cannot start.
- `kyubi service ...` on Linux answers that the service is the systemd unit: use `systemctl`.
- Uninstalling keeps `/var/lib/kyubi`, `/etc/kyubi` and `/var/log/kyubi` (Windows: the three
  `C:\ProgramData\Kyubi` folders, unless you answer Yes when asked). Delete them by hand only when
  the sealed log is no longer needed.
