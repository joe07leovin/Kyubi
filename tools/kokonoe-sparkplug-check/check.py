#!/usr/bin/env python3
"""Independent Sparkplug B check of what Kokonoe publishes on spBv1.0/#.

The decoder is generated at start from the Eclipse Tahu `sparkplug_b.proto`
next to this file (fetched from github.com/eclipse/tahu, `sparkplug_b/`),
NOT from the copy Kyubi vendors for its own tests. So a disagreement
between this script and Kokonoe's encoder is a bug in one of them, to be
looked at, never papered over.

Checks, per edge node, on the messages in the order they arrive:
  - every payload decodes; NBIRTH has seq 0, a bdSeq metric (Int64) and
    `Node Control/Rebirth` (Boolean false); a new NBIRTH has a new bdSeq;
  - DBIRTH metrics have a name, an alias and a datatype, unique per device;
  - seq is continuous 0..255 wrapping from NBIRTH (a QoS 1 redelivery with
    the DUP flag set is not counted as a break);
  - NDATA/DDATA metrics resolve their alias through the DBIRTH;
  - NDEATH carries the bdSeq of the NBIRTH it ends, exactly once per session;
    a second NBIRTH in one session (a rebirth) keeps that session's bdSeq;
  - templates (Sparkplug B 3.0): a definition only in NBIRTH, before any use;
    a DBIRTH/DDATA instance references a definition of the current birth, its
    members are members of that definition and carry the definition's types;
  - a metric whose `source` property is backfill or operator has
    is_historical set (the other direction is allowed: after a rebirth a
    replay is historical too, ADR 0018 step 7 (8));
  - nothing on the tree is retained, and no STATE/DDEATH appears; NCMD/DCMD
    are a host's commands and are only counted.

Run (Mosquitto on localhost, `kyubi run` publishing, Ctrl+C `run` to end):

  pip install -q paho-mqtt protobuf grpcio-tools && python3 tools/kokonoe-sparkplug-check/check.py --host 127.0.0.1 --port 1883 --ndeaths 1

Or check a recorded transcript (JSON lines of {"topic", "payload" hex}), such
as the one the templates test writes to $KYUBI_SPARKPLUG_TRANSCRIPT:

  python3 tools/kokonoe-sparkplug-check/check.py --file transcript.jsonl --expect-templates

Exit 0 only if no check failed and at least one NBIRTH was seen.
"""
import argparse
import collections
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))

# Tahu DataType values (sparkplug_b.proto).
INT64, BOOLEAN, TEMPLATE = 4, 11, 19
BACKFILL_SOURCES = ("backfill", "operator")


def load_proto():
    out = tempfile.mkdtemp(prefix="spb-pb-")
    if shutil.which("protoc"):
        cmd = ["protoc", f"--python_out={out}", f"--proto_path={HERE}", "sparkplug_b.proto"]
    else:
        cmd = [sys.executable, "-m", "grpc_tools.protoc", f"--python_out={out}", f"-I{HERE}", "sparkplug_b.proto"]
    try:
        subprocess.run(cmd, check=True)
        sys.path.insert(0, out)
        import sparkplug_b_pb2  # noqa: E402  (generated above)
    except BaseException:
        print("Failed decoder evidence: " + out, file=sys.stderr)
        raise
    else:
        sys.path.remove(out)
        shutil.rmtree(out)

    return sparkplug_b_pb2


class Checker:
    def __init__(self, pb, definition_prefix="_types_/"):
        self.pb = pb
        self.prefix = definition_prefix
        self.errors = []
        self.warnings = []
        self.counts = collections.Counter()
        self.nodes = {}  # (group, node) -> state
        self.qos = collections.defaultdict(set)
        self.lock = threading.Lock()

    def error(self, text):
        self.errors.append(text)
        print(f"FAIL {text}")

    def warn(self, text):
        self.warnings.append(text)
        print(f"warn {text}")

    def node(self, key):
        return self.nodes.setdefault(
            key,
            {
                "bd": None,
                "seq": None,
                "aliases": {},
                "templates": {},
                "instances": {},
                "deaths": collections.Counter(),
                "last_bd": None,
            },
        )

    def on_message(self, msg):
        with self.lock:
            self.check(msg)

    def check(self, msg):
        parts = msg.topic.split("/")
        if parts[0] != "spBv1.0" or len(parts) < 4:
            self.error(f"{msg.topic}: not a Sparkplug topic")
            return
        group, kind, node = parts[1], parts[2], parts[3]
        device = parts[4] if len(parts) > 4 else None
        self.counts[kind] += 1
        self.qos[kind].add(msg.qos)
        if msg.retain:
            self.error(f"{msg.topic}: retained (Kokonoe never retains Sparkplug)")
        if kind in ("NCMD", "DCMD"):
            # A host's command (ADR 0042); a rebirth request is answered with a new
            # NBIRTH under the same bdSeq, which the NBIRTH check accepts.
            self.counts["host-commands"] += 1
            return
        if kind in ("STATE", "DDEATH"):
            self.error(f"{msg.topic}: Kokonoe must never publish {kind}")
            return
        payload = self.pb.Payload()
        try:
            payload.ParseFromString(msg.payload)
        except Exception as e:  # noqa: BLE001
            self.error(f"{msg.topic}: payload does not decode: {e}")
            return
        state = self.node((group, node))
        if kind == "NDEATH":
            self.ndeath(msg, payload, state)
        elif kind == "NBIRTH":
            self.nbirth(msg, payload, state)
        elif kind in ("DBIRTH", "NDATA", "DDATA"):
            self.sequenced(msg, payload, state, kind, device)
        else:
            self.error(f"{msg.topic}: unexpected message type {kind}")

    def bdseq(self, topic, payload):
        found = [m for m in payload.metrics if m.name == "bdSeq"]
        if len(found) != 1:
            self.error(f"{topic}: {len(found)} bdSeq metrics, need exactly 1")
            return None
        m = found[0]
        if m.datatype != INT64 or not m.HasField("long_value"):
            self.error(f"{topic}: bdSeq must be Int64 with long_value (datatype {m.datatype}, {m.WhichOneof('value')})")
        return m.long_value

    def nbirth(self, msg, payload, state):
        if not payload.HasField("seq") or payload.seq != 0:
            self.error(f"{msg.topic}: NBIRTH seq must be 0, got {payload.seq if payload.HasField('seq') else 'none'}")
        if not payload.HasField("timestamp"):
            self.error(f"{msg.topic}: NBIRTH has no timestamp")
        bd = self.bdseq(msg.topic, payload)
        rebirth = [m for m in payload.metrics if m.name == "Node Control/Rebirth"]
        if len(rebirth) != 1 or rebirth[0].datatype != BOOLEAN or rebirth[0].boolean_value:
            self.error(f"{msg.topic}: NBIRTH needs `Node Control/Rebirth` as Boolean false")
        names = [m.name for m in payload.metrics]
        if len(names) != len(set(names)):
            self.error(f"{msg.topic}: duplicate metric names in NBIRTH")
        if bd is not None:
            if state["bd"] is not None:
                if bd != state["bd"]:
                    self.error(f"{msg.topic}: rebirth bdSeq {bd} != this session's {state['bd']}")
                self.counts["rebirths"] += 1
            elif state["last_bd"] is not None:
                if bd == state["last_bd"]:
                    self.error(f"{msg.topic}: new NBIRTH reuses bdSeq {bd}")
                elif bd != (state["last_bd"] + 1) % 256:
                    self.warn(f"{msg.topic}: bdSeq went {state['last_bd']} -> {bd}, not +1 mod 256")
            state["bd"] = bd
            state["last_bd"] = bd
        state["seq"] = 0
        state["aliases"] = {}
        state["instances"] = {}
        state["templates"] = {}
        for m in payload.metrics:
            if m.datatype != TEMPLATE:
                continue
            t = m.template_value
            if not m.HasField("template_value") or not t.is_definition:
                self.error(f"{msg.topic}: NBIRTH Template metric {m.name} is not a definition")
                continue
            if t.HasField("template_ref"):
                self.error(f"{msg.topic}: definition {m.name} has a template_ref")
            name = m.name[len(self.prefix):] if m.name.startswith(self.prefix) else m.name
            members = {}
            for member in t.metrics:
                if not member.HasField("name") or not member.HasField("datatype"):
                    self.error(f"{msg.topic}: definition {m.name} member without name and datatype")
                elif member.name in members:
                    self.error(f"{msg.topic}: definition {m.name} repeats member {member.name}")
                else:
                    members[member.name] = member.datatype
            state["templates"][name] = {"version": t.version, "members": members}
            self.counts["definitions"] += 1

    def ndeath(self, msg, payload, state):
        bd = self.bdseq(msg.topic, payload)
        if state["bd"] is None:
            self.warn(f"{msg.topic}: NDEATH with no NBIRTH seen (joined late); not checked")
            return
        if bd is not None and bd != state["bd"]:
            self.error(f"{msg.topic}: NDEATH bdSeq {bd} != NBIRTH bdSeq {state['bd']}")
        state["deaths"][state["bd"]] += 1
        if state["deaths"][state["bd"]] > 1:
            self.error(f"{msg.topic}: NDEATH twice for bdSeq {state['bd']}")
        state["bd"] = None
        state["seq"] = None

    def sequenced(self, msg, payload, state, kind, device):
        if state["seq"] is None:
            self.warn(f"{msg.topic}: {kind} before any NBIRTH of this session; not checked")
            return
        if not payload.HasField("seq"):
            self.error(f"{msg.topic}: {kind} has no seq")
            return
        want = (state["seq"] + 1) % 256
        if msg.dup and payload.seq == state["seq"]:
            self.counts["dup-redeliveries"] += 1
            return
        if payload.seq != want:
            self.error(f"{msg.topic}: seq {payload.seq}, expected {want} (after {state['seq']})")
        state["seq"] = payload.seq
        if kind == "DBIRTH":
            self.dbirth(msg, payload, state, device)
        else:
            self.data(msg, payload, state, device)

    def dbirth(self, msg, payload, state, device):
        aliases = {}
        names = set()
        for m in payload.metrics:
            if not (m.HasField("name") and m.HasField("alias") and m.HasField("datatype")):
                self.error(f"{msg.topic}: DBIRTH metric without name, alias and datatype: {m}")
                continue
            if m.name in names or m.alias in aliases:
                self.error(f"{msg.topic}: duplicate name or alias {m.name}/{m.alias}")
            names.add(m.name)
            aliases[m.alias] = m.name
            if m.datatype == TEMPLATE:
                ref = self.instance(msg.topic, m, state)
                if ref is not None:
                    state["instances"][(device, m.alias)] = ref
                    self.counts["instances"] += 1
        state["aliases"][device] = aliases

    def instance(self, topic, m, state):
        """Checks one Template instance; returns its definition name."""
        t = m.template_value
        if not m.HasField("template_value") or t.is_definition:
            self.error(f"{topic}: Template metric {m.name or m.alias} is a definition outside NBIRTH")
            return None
        definition = state["templates"].get(t.template_ref)
        if definition is None:
            self.error(f"{topic}: instance references {t.template_ref!r}, not defined in this NBIRTH")
            return None
        if t.HasField("version") and t.version != definition["version"]:
            self.error(f"{topic}: instance of {t.template_ref} version {t.version} != {definition['version']}")
        for member in t.metrics:
            want = definition["members"].get(member.name)
            if want is None:
                self.error(f"{topic}: {t.template_ref} has no member {member.name!r}")
            elif member.datatype != want:
                self.error(f"{topic}: {t.template_ref}.{member.name} datatype {member.datatype} != {want}")
        return t.template_ref

    def data(self, msg, payload, state, device):
        aliases = state["aliases"].get(device, {})
        for m in payload.metrics:
            if m.HasField("alias") and m.alias not in aliases:
                self.error(f"{msg.topic}: alias {m.alias} was not born in a DBIRTH")
            elif not m.HasField("alias") and not m.HasField("name"):
                self.error(f"{msg.topic}: metric with neither alias nor name")
            if m.datatype == TEMPLATE:
                if (device, m.alias) not in state["instances"]:
                    self.error(f"{msg.topic}: Template alias {m.alias} was not born as an instance")
                self.instance(msg.topic, m, state)
                for member in m.template_value.metrics:
                    self.value(msg.topic, member, m.is_historical)
                continue
            self.value(msg.topic, m, False)

    def value(self, topic, m, outer_historical):
        props = self.properties(m)
        self.counts["metrics"] += 1
        if props.get("quality") not in ("good", "uncertain", "bad"):
            self.error(f"{topic}: quality property is {props.get('quality')!r}")
        if "seq" not in props:
            self.error(f"{topic}: no `seq` property (the global seal id)")
        historical = outer_historical or (m.HasField("is_historical") and m.is_historical)
        if historical:
            self.counts["historical"] += 1
        if props.get("source") in BACKFILL_SOURCES:
            self.counts["backfill-or-operator"] += 1
            if not historical:
                self.error(f"{topic}: source {props['source']} without is_historical")

    @staticmethod
    def properties(metric):
        out = {}
        keys = list(metric.properties.keys)
        for key, value in zip(keys, metric.properties.values):
            which = value.WhichOneof("value")
            out[key] = None if which is None else getattr(value, which)
        return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--host", default="127.0.0.1")
    ap.add_argument("--port", type=int, default=1883)
    ap.add_argument("--username")
    ap.add_argument("--password", default=os.environ.get("MQTT_PASSWORD"))
    ap.add_argument("--secs", type=float, default=120, help="stop after this long")
    ap.add_argument("--ndeaths", type=int, default=0, help="stop after this many NDEATH (0: only --secs)")
    ap.add_argument("--expect-historical", action="store_true", help="fail unless a backfill/operator metric was seen")
    ap.add_argument("--expect-templates", action="store_true", help="fail unless Template definitions and instances were seen")
    ap.add_argument("--definition-prefix", default="_types_/", help="the layout's definition_prefix")
    ap.add_argument("--file", help="check a recorded transcript (JSON lines of topic, hex payload) instead of a broker")
    args = ap.parse_args()

    checker = Checker(load_proto(), args.definition_prefix)
    if args.file:
        import json
        import types

        with open(args.file, encoding="utf-8") as f:
            for line in f:
                if line.strip():
                    row = json.loads(line)
                    checker.on_message(types.SimpleNamespace(
                        topic=row["topic"], payload=bytes.fromhex(row["payload"]),
                        retain=row.get("retain", False), qos=row.get("qos", 1), dup=False))
        return finish(checker, args)

    import paho.mqtt.client as mqtt

    done = threading.Event()

    def on_connect(client, *_):
        client.subscribe("spBv1.0/#", qos=1)
        print("subscribed to spBv1.0/#")

    def on_message(client, userdata, msg):
        checker.on_message(msg)
        if args.ndeaths and checker.counts["NDEATH"] >= args.ndeaths:
            done.set()

    try:
        client = mqtt.Client(mqtt.CallbackAPIVersion.VERSION2, client_id="kokonoe-sparkplug-check")
    except AttributeError:  # paho-mqtt 1.x
        client = mqtt.Client(client_id="kokonoe-sparkplug-check")
    if args.username:
        client.username_pw_set(args.username, args.password)
    client.on_connect = on_connect
    client.on_message = on_message
    client.connect(args.host, args.port, keepalive=30)
    client.loop_start()
    done.wait(args.secs)
    time.sleep(0.5)
    client.loop_stop()
    client.disconnect()
    finish(checker, args)


def finish(checker, args):
    c = checker.counts
    print(
        f"\nmessages: { {k: v for k, v in sorted(c.items())} }; "
        f"QoS seen: { {k: sorted(v) for k, v in checker.qos.items()} }"
    )
    if not c["NBIRTH"]:
        checker.error("no NBIRTH seen: nothing was checked")
    if args.expect_historical and not c["backfill-or-operator"]:
        checker.error("no backfill/operator metric seen (--expect-historical)")
    if args.expect_templates and not (c["definitions"] and c["instances"]):
        checker.error("no Template definition and instance seen (--expect-templates)")
    if not c["backfill-or-operator"]:
        print("note: no backfill/operator metric in this window; is_historical on backfill was not exercised")
    print(f"{len(checker.errors)} failures, {len(checker.warnings)} warnings")
    sys.exit(1 if checker.errors else 0)


if __name__ == "__main__":
    main()
