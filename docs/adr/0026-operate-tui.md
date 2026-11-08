# ADR 0026: Operate consumes the read-only status port

> **Current reading (2026-11-08):** Implemented inside kyubi open, F2; standalone kyubi operate
> was removed by 0027. Historical chart limits are refined by owned presentation policy (0033);
> sample freshness is not a compliance or health certificate.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Operate implemented; unified entry in ADR 0027 and WAL Inspect in ADR 0028.
- **Date:** 2026-11-03

## Decision

`kyubi operate` renders the existing versioned StatusRead contract. The TUI
has no filesystem, WAL, MQTT or OPC UA adapter dependency. The composition root
supplies the same backend as `status`; StatusRead is Send so a dedicated bounded
background reader can sample without blocking terminal input. Quit does not join
a stalled reader and never stops the collector. A one-slot channel bounds updates.

Wide terminals show sources, aggregate activity and an inspector. Below 120
columns activity and source/delivery navigation stack; `i` opens an inspector
overlay. Below 40x12 a resize notice retains quit/help handling. Tab switches
source versus publication-face navigation; j/k or arrows select, i/Enter inspect,
? shows current-screen help, Esc closes overlays, q/Ctrl+C quits. This screen has
no apply, approval, device-write or configuration-edit path. Configure remains
`kyubi open`; no fake Inspect tab implies the WAL browser already exists.

Reuse the shared terminal-native Theme, ANSI semantic palette, bold/reversed
selection, NO_COLOR/--color never and Unicode/ASCII fallbacks. Clip by display
width through Theme.fit; raw strings are never byte-sliced. Long IDs cannot hide
health labels. Selection follows device/face identity when rows are inserted.

Activity is labelled aggregate: source selection changes the inspector, not the
global counters. The traffic sparkline stores at most 60 timestamped samples in a
60-second window. Missing seconds/samples remain gaps, not zero traffic. Repeated
reads of one cache do not add samples. Process restart/clock rollback clears the
trend. Narrow charts label the actual visible time range; heights scale to the
visible peak. Rates/durations come from the backend, not estimates in the TUI.

Freshness and last-sampled process phase are prominent. Missing data is unavailable;
stale/failed samples cannot retain healthy colours. Reader errors explicitly label
any retained sample, and errors before the first sample do not invent one. Session
evidence, local value age, append+sync, PUBACK duration, persisted raw-record backlog
and runtime audit refs retain the distinctions in ADR 0025. This is operational
inspection, not a liveness/authorization probe or whole-chain verification badge.

## Evidence and scope

Committed TestBackend snapshots at 80x24 and 160x50 cover Operate, help and the
inspector; additional snapshots cover NO_COLOR and ASCII. The shared snapshot
serializer records every cell style. Tests cover keys, stale/unavailable data,
small terminals, unavailable acknowledgements, bounded/gapped trends, restart,
clock rollback and stable selection. Existing Configure/review key and screen
tests remain unchanged in behavior. `cargo run -p kyubi-tui --example operate
-- --dump` prints deterministic previews without a collector or terminal session.

WAL Inspect, capacity/free-space sampling, command progress and per-device rate
charts remain later gates. No synthetic data enters the actual Operate screen.
