# Audited simulator return path

Implemented and rehearsed on macOS, 2026-11-03, against the existing Docker
`mcr.microsoft.com/iotedge/opc-plc` simulator. The existing collector remains
read-only. Device writes require the separate opt-in `kyubi-gateway` process.

```text
consumer → MQTT request → gateway → write WAL: request → independent approval
                                         → attempt/target claim → OPC UA Write
normal Source ← simulator → raw WAL → Kyubi Host → MQTT consumer
                                └→ gateway → write WAL: confirmed → MQTT result
```

## Write packages (write-v1)

Writes go through installed write packages; the gateway knows no protocol. A
package is a normal reviewed install (`kyubi adapters review/install`) whose
manifest has resource `write` and contract `write-v1`. On `Declare` the
digest-pinned artifact states what it can write: namespace (the normal
source's), value encodings, native value range, single-attempt deadline range,
readback (`normal_source`) and, optionally, the workspace settings owner it
resolves. A person approves a package for writing by listing its exact id and
digest under `[[writers]]` in the gateway configuration; each `[[points]]` entry
names its `package`. Anything else is refused at startup and never launched.
The gateway drives each target's package through the existing `WriteDriver`
port, coordinator, journal and ledger: one process per target, no device I/O on
`Open`, one bounded `Write` per approved command, an unanswered attempt is
Uncertain and its session discarded. The collector and destination hosts
refuse write packages. Every package passes the shared write suite
(`kyubi_gateway::write_contract_tests!`); start from `crates/template-write`
and `connectors/template-write` ([tutorial](tutorials/write-template.md)).

Names, words and numbers the gateway uses (intake action names, message field
names, refusal words, kill-switch words, target/identity/rate/size bounds) live
in the shipped `crates/kyubi-gateway/src/gateway-layout.toml`, the compiled
default of the run-time document `gateway-layout.toml`. A site supplies a whole
replacement with `layout = "<path>"`; it is bound into the policy digest and a
malformed one is refused with its cause, never replaced by the default. The
`kyubi-gateway` binary is built by `kyubi-gateway-broker`, the composition root
that adds the broker intake. The broker's topic templates are the intake's own
data: an optional `[topics]` table (`request`, `result`, as in
`connectors/native-mqtt/command-topics.toml`) in the gateway configuration,
bound into the digest by the gateway and read only by the broker intake.

A write package's own files (`write.toml`, `setup.toml`, a policy) are run-time
documents in the same way as for sources and destinations: compiled defaults,
replaced by reviewed inventory-pinned documents that the gateway hands to the
package process. A replaced `write.toml` changes what the package declares, and
so the approval digest; a malformed one is refused.

A server acceptance is **AwaitingReadback**, never Confirmed. Confirmation cites
a newer, fresh, Good native Int16 reading from the normal raw WAL for the exact
channel/value. This is observed agreement, not proof of physical actuation or
causation when another writer can touch the point.

## Reviewed native driver operating settings

The OPC UA write package (`kyubi-opcua-write`, folder `connectors/native-opcua-write`)
declares the settings owner below; the gateway passes the reviewed document to
the package, which resolves it, and binds the result into the digest without
interpreting it. In `kyubi open`, F1 **Shift+P** lists **Native OPC UA command driver** alongside
the other registered component owners. Edit its declared limits, Enter to check,
Ctrl+R to review and `y` to save. This checks settings only: it does not open a
device session, grant writes, approve a command or attest gateway activation.
The common settings-file export/review/confirm action is equivalent:

```text
kyubi workspace settings export --owner kyubi-opcua-write-native --out driver.toml
kyubi workspace settings apply driver.toml
kyubi workspace settings apply driver.toml --confirm <printed-settings-review>
```

Both interfaces use the same validation, exact-byte review and workspace revision
checks. The base configuration stays unchanged. The owner declares SDK array,
string, byte-string, chunk-count, sent/received chunk, message-size, channel lease,
session lease and service-request limits using the existing shared native SDK
schema. Publish-only settings are omitted because this driver makes one attempt
without a subscription. Best-effort disconnect has its own millisecond setting.
The outer command deadline still bounds SDK work and cleanup; increasing either
limit cannot extend an approval or authorize a retry. Defaults/ranges/help are
owned by `kyubi-opcua-common/src/{native-sdk-policy,write-settings}.toml`;
historical absent policy retains frozen compatibility assets.

Restart the **separate gateway**, selecting the exact reviewed workspace:

```text
kyubi-gateway --config gateway.toml --settings-database <state>/settings.db --workspace-config channels.toml --workspace-store <state>/mapping.csv --describe
kyubi-gateway --config gateway.toml --settings-database <state>/settings.db --workspace-config channels.toml --workspace-store <state>/mapping.csv
```

Use the same collector ID in the gateway and collector configuration. Paths are
explicit: no store-location guessing, background repair or alternative settings
database is introduced. The gateway verifies the existing mapping/rules/collection
digest against the acknowledged mapping-history WAL, checks the base configuration
and collector identity, and pins the requested owner policy at startup. Missing,
modified, unsealed, pending or stale workspace evidence refuses startup. Recover
an interrupted import through Kyubi, then review/retry. Workspace input admission
uses the selected `runtime.runtime_input_max_bytes`; increase it through the
existing reviewed settings action when a legitimate bundle exceeds that budget.

`--describe` is an explicit diagnostic: it reports the captured bundle/revision,
effective driver limits and command-policy digest without opening a device or
write WAL. Selected policy and revision are bound into the authorization digest
and policy archive; approvals for the previous digest do not become approvals for
the new one. The running gateway retains its captured policy after another F1
save. Collector activation does not attest gateway activation. Launches without
workspace selection preserve the previous policy bytes/digest and frozen driver
behavior. Production credentials/fencing and manual hardware qualification remain
separate from this simulator-only operating-settings workflow.

## Run the isolated rehearsal

> Pending: `tools/command-demo` still writes the earlier gateway configuration
> (no `[[writers]]`, `package`, `data_dir` or `packages_dir`) and does not install the
> OPC UA write package, so its scripts are refused until they are updated.

Prerequisites: Rust toolchain from the repository, Python 3.11+, Docker and local
Mosquitto tools (`mosquitto`, `mosquitto_passwd`, `mosquitto_pub`, `mosquitto_sub`).
Start the existing simulator on loopback port 50000. If it already runs, reuse it;
do not create a second container on the same port. For a new simulator:

```sh
docker run -d --name kyubi-return-plc -p 127.0.0.1:50000:50000 \
  mcr.microsoft.com/iotedge/opc-plc
cargo build -p kyubi-bin -p kyubi-gateway-broker -p kyubi-opcua-write
python3 tools/command-demo/rehearse.py "$HOME/kyubi-return-rehearsal" \
  --binary target/debug/kyubi --gateway target/debug/kyubi-gateway
```

The output folder must be new. The script owns a separate authenticated broker
on an available loopback port, collector and gateway. It reuses the simulator,
changes one static Int16 by one, verifies confirmation and competing-user Busy,
retries the original ID, rejects a live retained request, then restores the
original value through a second independently approved, audited command. It
verifies both WAL chains and saves `audit.txt`, `messages.json`, verification
results and process logs. It never stops existing brokers or the simulator.
If interrupted after a write, inspect the audit and restore through the gateway;
cleanup is not an assurance of restoration after abrupt termination.

## Interactive walkthrough

Prepare a new folder, leaving the repository and previous demo state intact:

```sh
python3 tools/command-demo/prepare.py "$HOME/kyubi-return-demo"
```

In separate terminals, from the repository root:

```sh
mosquitto -c "$HOME/kyubi-return-demo/mosquitto.conf" -v
```

```sh
. "$HOME/kyubi-return-demo/env.sh"
target/debug/kyubi --config "$HOME/kyubi-return-demo/channels.toml" run
```

```sh
. "$HOME/kyubi-return-demo/env.sh"
target/debug/kyubi-gateway --config "$HOME/kyubi-return-demo/gateway.toml"
```

Watch values and correlated results:

```sh
python3 tools/command-demo/client.py "$HOME/kyubi-return-demo" watch --as observer
```

Read the current value first. Choose a change within 100 native Int16 units and
request it with a unique ID; the example assumes the initial value is 20846:

```sh
python3 tools/command-demo/client.py "$HOME/kyubi-return-demo" request \
  --as consumer-a --value 20847 --id demo-1
python3 tools/command-demo/client.py "$HOME/kyubi-return-demo" approve \
  --as operator-b --id demo-1
```

Expect Pending → Executing → AwaitingReadback → Confirmed. Approval must arrive
within 30 seconds of request issue. Repeating the same request command reuses
its saved issue/expiry times and durable receipt; it never creates a second
attempt. Changed intent needs a new ID. Observe, then restore the original value
with a new request and independent approval. `watch` reads broker ACLs for the
chosen actor; observer sees all demo results and telemetry.

The static simulator point only emits on change. Its baseline ages out after
60 seconds without a new reading, and writes then refuse safely. Restarting the
read-only collector obtains a fresh baseline for this demonstration; a reusable
normal-source refresh capability is still needed for long-idle static points.
No restart is required between the successful changing-value commands.

Stop the gateway and collector with Ctrl+C. Inspect both histories:

```sh
target/debug/kyubi --config "$HOME/kyubi-return-demo/channels.toml" \
  read --log "$HOME/kyubi-return-demo/state/write" --last 30
target/debug/kyubi --config "$HOME/kyubi-return-demo/channels.toml" \
  verify --log "$HOME/kyubi-return-demo/state/write"
```

`state/raw` holds readings; `state/write` holds commands using the **same WAL
engine**, independent chains and writer locks. `state/write.policies/<digest>.json`
archives the normalized policy/configuration before commands can execute. It
contains credential references, not passwords. `credentials.json`, `env.sh` and
`passwd` contain local demo secrets; keep them private and out of Git.

## Shared boundaries and recovery

| Component | Responsibility |
|---|---|
| core command/execution types | Pure review, identities, bounds and canonical audit records; no runtime or protocol I/O. |
| `kyubi-command` | LogStore-backed dedupe, lifecycle, per-target ownership and replay; only core/thiserror dependencies; ceilings come from the caller. |
| `kyubi-write-process` | write-v1 frames, package-side server and manifest builder; core only. |
| `kyubi-gateway` | Protocol-free runtime over injected intake/result/driver ports, write package host, layout data, shared write suite. |
| `kyubi-gateway-broker` | Composition root of the `kyubi-gateway` binary: adds the broker intake. |
| `kyubi-command-mqtt` | MQTT5 intake/result transport; preserves retained flags and resubscribes on reconnect. |
| `kyubi-opcua-common` | Canonical address and namespace resolution shared by read/write adapters; native types only. |
| `kyubi-opcua-write` | Installed write package: one bounded native Int16 Write in its own session; no approvals, WAL or intake. |

There is one authoritative gateway for each controlled target. Different IDs
competing for a claimed target receive a sealed TargetBusy refusal. Acceptance
and uncertainty retain the claim; a timeout never frees it. Replay restores
outstanding execution intents as Uncertain and never resends them. A later
fresh matching normal-source reading can reconcile the claim. There is no
manual force-release or distributed fencing in this profile. Historical
approval alone is data, never an execution permit.

With the shipped layout there are 1–64 allowlisted targets, 1–32 requesters and
1–32 separate approvers, up to 10,000 retained command IDs without eviction, 64
inbound deliveries and one worker queue slot per target. Intake is limited to
20 messages/second/principal; dispatch review allows at most 10/second/gateway
and 4/second/target. Each is a layout value. Excess is
refused and audited, not queued for later actuation. Audit operations hold a
shared mutex; network operations never hold it. A slow native attempt therefore
does not hold the coordinator hostage. Audit failure intentionally stops new
writes across the gateway; the collector is a different process.

Native attempts are bounded by the configured deadline, within the package's
declared range (1–30,000 ms for the shipped packages), clamped to request expiry;
the demo uses 5 seconds. Confirmation has its own 1–30,000 ms budget after the
maximum write window, then becomes Uncertain. SIGINT/SIGTERM stop intake and let
owned bounded workers finish, close the audit WAL and leave outstanding claims
for replay. Filesystem flush latency is not a real-time shutdown guarantee.

## Security and production limits

This is explicitly a **loopback simulator profile**, not a plant-write release.
The native session is independent but anonymous/unencrypted, with explicit
consent and literal loopback endpoint restrictions. Production secured OPC UA
writer identities, TLS/remote broker authorization, distributed fencing, manual
uncertainty resolution and hardware power-loss qualification remain separate
work. Do not forward the simulator or demo broker to a plant network.

MQTT actors come from topic paths constrained by the generated broker username
ACLs; payload actor claims are forbidden. This assumes those ACLs are installed
and unchanged. Each requester can write only its own request topic; operator-b
can write approvals; the reader can publish telemetry but no commands. The demo
operator owns all local credentials; this demonstrates separate principals, not
a production identity provider or secret provisioning service.

MQTT PUBACK alone does not mean durable acceptance. Producers await the gateway
application receipt and retry identical intent under the same ID after a lost
receipt. Result publications are non-retained and not a separate durable outbox;
the WAL/ID lookup is authoritative. Broker-rejected traffic is not delivered to
the gateway and therefore belongs in broker logs, not its command WAL.

Additional protocols or business operations implement their own write driver
and typed profiles as needed. No Source gains a write method and no ontology
rule or permission changes automatically from command history.

## Runtime mapping follow-up

The collector now validates mapping, collection and connection revisions live and seals their runtime
selection in its raw WAL; the separate write gateway's allowlist is unaffected.
Only fixed edge/storage/global settings require a restart. Source origin/epoch
binding prevents readings from a moved endpoint from authorizing the gateway's
old allowlist. Upgrade/start the collector first: legacy unbound readings are
refused by the gateway. See
[ADR 0023](adr/0023-runtime-mapping-activation.md) and the
[operations/WAL TUI plan](operations-tui.md). `runtime-status.json` records the
last decision; it is not a liveness signal.
