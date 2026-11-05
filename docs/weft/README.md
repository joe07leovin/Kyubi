# Kokonoe on Mosquitto: ACLs and the manual demo (ADR 0018, step 8)

Kokonoe is Kyubi's publishing layer. The existing `[weft]` configuration
section and MQTT topic names are used throughout this demo.

- [mosquitto.conf](mosquitto.conf): no anonymous access, password file, ACL file, persistence.
- [acl](acl): the `kyubi` user can only write `weft/#`, `weft-meta/#` and
  `spBv1.0/<group>/#`, and it reads nothing. `egress` and `ops` can only read. No other user
  can write. Nobody is granted a `cmd` topic, NCMD or DCMD (ADR 0012).
- Credentials are never put in `channels.toml`. Its `[weft.credentials]` section names an
  environment variable (`*_env`) or a file (`*_file`, read relative to the folder `kyubi`
  is started in).

## Demo

Run these from the repository root. You need Docker, and `mosquitto_sub` for watching
(`brew install mosquitto`).

```sh
# 1. Passwords, from the environment only.
export KYUBI_MQTT_PASSWORD=kyubi-dev EGRESS_MQTT_PASSWORD=egress-dev OPS_MQTT_PASSWORD=ops-dev
mkdir -p demo-weft && cp docs/weft/mosquitto.conf docs/weft/acl demo-weft/
docker run --rm -v "$PWD/demo-weft:/mosquitto/config" eclipse-mosquitto:2 sh -c \
  'mosquitto_passwd -c -b /mosquitto/config/passwd kyubi "$0" &&
   mosquitto_passwd -b /mosquitto/config/passwd egress "$1" &&
   mosquitto_passwd -b /mosquitto/config/passwd ops "$2"' \
  "$KYUBI_MQTT_PASSWORD" "$EGRESS_MQTT_PASSWORD" "$OPS_MQTT_PASSWORD"

# 2. Start Mosquitto with the ACL, and the OPC UA simulator.
docker run --rm -d --name weft-mosquitto -p 1883:1883 -v "$PWD/demo-weft:/mosquitto/config" eclipse-mosquitto:2
docker run --rm -d --name opc-plc -p 50000:50000 mcr.microsoft.com/iotedge/opc-plc \
  --pn=50000 --autoaccept --unsecuretransport

# 3. A config with Kokonoe on. Unmapped channels are published (JSON only) so values show up
#    without a mapping. Sparkplug carries mapped points only, so before a mapping is
#    imported it shows just NBIRTH and NDEATH.
cp config/channels.toml demo-weft/channels.toml
echo kyubi > demo-weft/user
cat >> demo-weft/channels.toml <<'EOF'

[weft]
enabled = true
publish_unmapped = true
sparkplug_group = "plant"
sparkplug_edge_node = "edge-dev"
shutdown_timeout_ms = 3000

[[weft.broker]]
host = "localhost"
port = 1883

[weft.credentials]
username_file = "demo-weft/user"
password_env = "KYUBI_MQTT_PASSWORD"
EOF

# 4. Watch: values and Sparkplug as Egress reader, meta as ops (3 terminals).
mosquitto_sub -h localhost -u egress -P "$EGRESS_MQTT_PASSWORD" -v -t 'weft/#'
mosquitto_sub -h localhost -u egress -P "$EGRESS_MQTT_PASSWORD" -v -t 'spBv1.0/#'
mosquitto_sub -h localhost -u ops -P "$OPS_MQTT_PASSWORD" -v -t 'weft-meta/#'

# 5. Run (4th terminal). Ctrl+C: the meta window shows _status offline and the
#    spBv1.0 window shows NDEATH, both within shutdown_timeout_ms.
cargo run -p kyubi-bin -- --config demo-weft/channels.toml --state demo-weft/state run

# 6. ACL checks: each should be refused. mosquitto_pub reports no error with MQTT 3.1.1,
#    so look at the broker log: `docker logs weft-mosquitto` shows "denied PUBLISH".
mosquitto_pub -h localhost -u egress -P "$EGRESS_MQTT_PASSWORD" -t 'weft/x/state' -m hi
mosquitto_pub -h localhost -u kyubi -P "$KYUBI_MQTT_PASSWORD" -t 'spBv1.0/plant/DCMD/edge-dev' -m hi

# Clean up.
docker stop weft-mosquitto opc-plc && rm -rf demo-weft
```

`spBv1.0` payloads are protobuf, so `mosquitto_sub` shows them as binary. Add `-F '%t %l'`
to see each topic with the payload's length instead.

## Tests (step 9)

`#[ignore]` end-to-end tests and the soak need Docker; commands and what each proves are in
ADR 0018 (Tests). The independent Sparkplug decode, with `kyubi run` publishing to the
broker above:

```sh
pip install -q paho-mqtt protobuf grpcio-tools && python3 tools/weft-sparkplug-check/check.py --host 127.0.0.1 --port 1883 --username egress --password "$EGRESS_MQTT_PASSWORD" --ndeaths 1
```
