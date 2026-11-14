# MQTT subscribe in

One channel is one exact topic. The MQTT subscription remains QoS 0 and sends no
publisher/broker acknowledgement. Publications while disconnected are not retained
for this subscriber; those intervals are reported as loss.

Admitted batches use the sealed-through contract. One bounded, checksummed pending
observation batch is retained durably in the source's private directory before it
is offered. This is unconfirmed data, not confirmed progress: only the exact
receipt advances the confirmed sequence and clears that batch. Open trusts the
verified WAL token; a local confirmed cache cannot override missing/older WAL
evidence. A lost receipt is reconciled without emitting the sealed batch again.
Replayed data does not claim the current network link is up; the restart interval
is reported when live intake resumes.

`replay.toml` bounds the token and one pending batch. This protects observations
already admitted by the package; it does not add persistent MQTT sessions or
recover publications made while offline. Sparkplug's live behavior is unchanged.

See `docs/tutorials/adapter-native-mqtt-in.md` for the loopback and broker commands.
