# Ask the running process, not an old photograph

`kyubi status` inspects retained evidence. Runtime probes are like asking the
operator at the machine: recovery, current progress and usable storage are
different questions. Probes never send device commands or repair evidence.

The Helm chart configures a private loopback listener for either the collector
or Nexo. Its three probes use the same normal commands:

```sh
kyubi service probe startup
kyubi service probe liveness
kyubi service probe readiness
```

Try these in a disposable pod with the starter simulator connected and idle.
Each prints `Runtime probe ...: Running` and exits successfully. A stopped
simulator alone does not mean a dead collector: the collector still processes
its outage and durable evidence. Stop the Kyubi process instead: a separate
probe cannot connect, even if its retained status is readable.

For a native disposable run, create an absolute-path `runtime-probes.toml`:

```toml
bind = "127.0.0.1:9473"
frame_bytes = 1024
deadline_ms = 5000
progress_ms = 60000
recovery_ms = 600000
connections = 2
storage_reserve_bytes = 1048576
```

Use a disposable configured simulator workspace from the
[adapter starter guide](../adapter-starter-kit.md), with `channels.toml` and this
policy file in that workspace. In PowerShell:

```powershell
$env:KYUBI_PROBE_SETTINGS = (Resolve-Path ./runtime-probes.toml).Path
$env:KYUBI_PROBE_SETTINGS_BYTES = '8192'
kyubi --config channels.toml run
```

In another terminal, set the same two variables and run the three probe commands.
The settings are opt-in;
ordinary native commands do not start another listener by default.

During valid recovery, startup and readiness refuse; liveness allows the
configured recovery grace. Helm's startup probe defers normal probes until
recovery finishes. A stalled owner later fails liveness and readiness. A known
full/corrupt evidence store reports `Blocked`: readiness refuses, liveness
stays successful so Kubernetes does not repeatedly restart damaged storage.
Restore capacity or investigate corruption independently, then deliberately
restart the blocked process. No evidence is deleted automatically. Nexo
readiness round-trips its owner and checks registry/copy storage; an open
public TCP socket alone grants nothing.
