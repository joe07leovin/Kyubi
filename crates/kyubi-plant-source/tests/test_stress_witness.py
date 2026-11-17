"""The polled-PLC and event-outstation simulators witness what they send, and nothing else.

Clients here decode answers independently of the simulators; the stress tool's own Ledger
then proves its negative checks (an under-claim, a dropped receipt) catch these readers too.
"""
import json
from pathlib import Path
import runpy
import socket
import struct
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[3]
FIXTURE = runpy.run_path(str(Path(__file__).with_name("fixture.py")))
LEDGER = runpy.run_path(str(ROOT / "tools/stress/counting.py"))["Ledger"]
FIELDS = set(json.loads((ROOT / "tools/stress/ledger.schema.json").read_text())["properties"])


def crc(data):
    value = 0
    for b in data:
        value ^= b
        for _ in range(8):
            value = (value >> 1) ^ (0xa6bc if value & 1 else 0)
    return (~value) & 65535


class Simulator:
    def __init__(self, reader, directory, sharing_reader=False, **profile):
        self.directory = Path(directory)
        self.profile = dict(source=reader, control_poll_seconds=0.01, run_seconds="1000",
                            ledger=str(self.directory / "sent.jsonl"), ledger_bytes=1 << 20,
                            inventory=str(self.directory / "channels.json"), start=str(self.directory / "start"),
                            stop=str(self.directory / "stop"), finished=str(self.directory / "finished"),
                            claims=str(self.directory / "claims.json"))
        self.profile.update(profile)
        path = self.directory / "profile.json"
        path.write_text(json.dumps(self.profile))
        script = ROOT / "connectors" / reader / "simulate.py"
        command = [sys.executable, str(script), "0", "--stress", str(path)]
        if sharing_reader:
            # Test-only Windows sharing emulator in the simulator process. No timing
            # lottery: every replacement fails while the parent holds its reader.
            bootstrap = self.directory / "sharing.py"
            bootstrap.write_text("""import runpy, sys
from pathlib import Path
replace = Path.replace
def sharing_replace(source, destination):
    if Path(destination).with_name('reader-open').exists():
        raise PermissionError(13, 'Windows reader denies delete sharing', str(destination))
    return replace(source, destination)
Path.replace = sharing_replace
sys.argv = sys.argv[1:]
runpy.run_path(sys.argv[0], run_name='__main__')
""")
            command.insert(1, str(bootstrap))
        self.child = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        self.points = json.loads(self.child.stdout.readline().split(" ", 1)[1])
        self.port = int(self.child.stdout.readline().rsplit(":", 1)[1])

    def connect(self):
        return socket.create_connection(("127.0.0.1", self.port), timeout=5)

    def rows(self):
        path = self.directory / "sent.jsonl"
        return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []

    def claims(self):
        return json.loads((self.directory / "claims.json").read_text())["sent"]

    def stop(self):
        if self.child.poll() is None:
            self.child.kill()
        self.child.wait(5)
        self.child.stdout.close()
        self.child.stderr.close()


def wait(condition, seconds=5):
    deadline = time.monotonic() + seconds
    while not condition():
        if time.monotonic() > deadline:
            raise AssertionError("condition not reached")
        time.sleep(0.01)


def receive(connection, count):
    data = b""
    while len(data) < count:
        chunk = connection.recv(count - len(data))
        if not chunk:
            raise ConnectionError("closed")
        data += chunk
    return data


def melsec_read(connection, offset):
    data = struct.pack("<HHH", 8, 0x0401, 0) + offset.to_bytes(3, "little") + bytes([0xa8]) + struct.pack("<H", 1)
    connection.sendall(bytes.fromhex("500000ffff0300") + struct.pack("<H", len(data)) + data)
    header = receive(connection, 9)
    body = receive(connection, int.from_bytes(header[7:9], "little"))
    assert header[:7] == bytes.fromhex("d00000ffff0300") and body[:2] == b"\0\0"
    return int.from_bytes(body[2:4], "little")


def dnp3_request(connection, application):
    data = bytes([0xc0]) + application
    head = b"\x05\x64" + bytes([len(data) + 5, 0xc4]) + struct.pack("<HH", 10, 1)
    out = head + struct.pack("<H", crc(head))
    for at in range(0, len(data), 16):
        out += data[at:at + 16] + struct.pack("<H", crc(data[at:at + 16]))
    connection.sendall(out)


def dnp3_response(connection):
    """Reassemble FIR..FIN transport segments, checking every CRC and segment number."""
    application, expected = b"", None
    while True:
        head = receive(connection, 10)
        assert head[:2] == b"\x05\x64" and int.from_bytes(head[8:], "little") == crc(head[:8])
        size, data = head[2] - 5, b""
        while len(data) < size:
            block = receive(connection, min(16, size - len(data)))
            assert int.from_bytes(receive(connection, 2), "little") == crc(block)
            data += block
        transport = data[0]
        assert bool(transport & 0x40) == (expected is None)
        assert expected is None or transport & 63 == expected
        expected = ((transport & 63) + 1) & 63
        application += data[1:]
        if transport & 0x80:
            return application


def dnp3_values(application):
    """Independent g30v1 / g32v3 decode into the reader's documented JSON value."""
    out, body = [], application[4:]
    while body:
        group, variation, qualifier = body[:3]
        body = body[3:]
        if group == 1:
            body = body[2 + 1:]
            continue
        if qualifier in (0, 1):
            width = 1 + qualifier
            start = int.from_bytes(body[:width], "little")
            stop = int.from_bytes(body[width:2 * width], "little")
            body, indexes, prefix = body[2 * width:], range(start, stop + 1), 0
        else:
            prefix = 1 if qualifier == 0x17 else 2
            count = int.from_bytes(body[:prefix], "little")
            body, indexes = body[prefix:], range(count)
        length = 5 if group == 30 else 11
        for index in indexes:
            if prefix:
                index, body = int.from_bytes(body[:prefix], "little"), body[prefix:]
            raw, body = body[:length], body[length:]
            out.append(("analog:" + str(index), dict(
                address="analog:" + str(index), group=group, variation=variation, flags=raw[0],
                value=struct.unpack("<i", raw[1:5])[0], wire_hex=raw.hex(),
                source_time_ms=int.from_bytes(raw[5:], "little") if group == 32 else None)))
    return out


def count(rows, sealed, claimed=None, drop=None):
    """Feed witness rows and independently decoded seals into the stress tool's own ledger."""
    with tempfile.TemporaryDirectory() as directory:
        ledger = LEDGER(Path(directory) / "counts.sqlite", 10 ** 6, "evidence")
        try:
            for row in rows:
                ledger.sent(row)
            for record, (channel, value) in enumerate(sealed, 1):
                ledger.sealed(dict(record=record, kind="reading", name=channel, value=value))
                if record != drop:
                    ledger.delivered(dict(sequence=record, evidence=[record]))
            return ledger.compare(True, True, True, claimed)
        finally:
            ledger.close()


class Melsec(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def simulator(self, **profile):
        settings = dict(points=3, address_prefix="D:", period_seconds=0.2, finish_repeats=2,
                        channel=dict(protocol=dict(namespace="melsec-mc"), encoding="u16be"))
        settings.update(profile)
        simulator = Simulator("native-melsec-mc", self.root, **settings)
        self.addCleanup(simulator.stop)
        return simulator

    def test_default_answer_is_unchanged_without_a_profile(self):
        child = subprocess.Popen([sys.executable, str(ROOT / "connectors/native-melsec-mc/simulate.py"), "0"],
                                 stdout=subprocess.PIPE, text=True)
        try:
            port = int(child.stdout.readline().rsplit(":", 1)[1])
            with socket.create_connection(("127.0.0.1", port), timeout=5) as connection:
                self.assertEqual([melsec_read(connection, 0), melsec_read(connection, 5)], [1, 7])
        finally:
            child.kill()
            child.wait(5)
            child.stdout.close()

    def test_only_measured_answers_are_witnessed_and_repeats_are_replays(self):
        simulator = self.simulator()
        self.assertEqual(simulator.points, ["D:0", "D:1", "D:2"])
        inventory = json.loads(Path(simulator.profile["inventory"]).read_text())
        self.assertEqual(inventory[0], dict(protocol=dict(namespace="melsec-mc"), encoding="u16be", address="D:0"))
        sealed = []
        with simulator.connect() as connection:
            melsec_read(connection, 0)
            self.assertEqual(simulator.rows(), [], "Setup traffic is outside the measurement window")
            Path(simulator.profile["start"]).touch()
            for _ in range(8):
                sealed += [("native-melsec-mc/D:" + str(i), melsec_read(connection, i)) for i in range(3)]
                time.sleep(0.05)
            melsec_read(connection, 7)  # An unselected address is answered, never offered.
        wait(lambda: simulator.claims() == len(simulator.rows()) == 24)
        rows = simulator.rows()
        self.assertTrue(all(set(row) <= FIELDS and type(row["time_ms"]) is int for row in rows))
        self.assertEqual([(r["channel"], r["value"]) for r in rows], sealed)
        firsts = {(r["channel"], r["value"]) for r in rows if not r["replayed"]}
        self.assertEqual(len(firsts), sum(not r["replayed"] for r in rows), "A state is first sent once")
        self.assertTrue(any(r["replayed"] for r in rows))
        self.assertTrue(count(rows, sealed, simulator.claims())["passed"])

    def test_closed_peer_claims_retry_while_idle_after_reader_releases(self):
        simulator = self.simulator(sharing_reader=True)
        with simulator.connect() as connection:
            melsec_read(connection, 0)
        wait(lambda: (self.root / "claims.json").exists())
        with (self.root / "claims.json").open() as reader:
            (self.root / "reader-open").touch()
            Path(simulator.profile["start"]).touch()
            with simulator.connect() as connection:
                for i in range(24):
                    melsec_read(connection, i % 3)
                connection.shutdown(socket.SHUT_WR)
                self.assertEqual(connection.recv(1), b"", "Peer checkpoint completed before release")
            wait(lambda: len(simulator.rows()) == 24)
            self.assertEqual(json.load(reader), {"sent": 0})
            self.assertEqual(simulator.claims(), 0)
        (self.root / "reader-open").unlink()
        # No new peer or send: only the periodic checkpoint can repair the count.
        wait(lambda: simulator.claims() == len(simulator.rows()) == 24)
        self.assertIsNone(simulator.child.poll())

    def test_stop_freezes_state_and_finishes_after_declared_repeats(self):
        simulator = self.simulator()
        Path(simulator.profile["start"]).touch()
        Path(simulator.profile["stop"]).touch()
        with simulator.connect() as connection:
            values = [[melsec_read(connection, i) for i in range(3)] for _ in range(2)]
            time.sleep(0.3)
            values.append([melsec_read(connection, i) for i in range(3)])
        self.assertEqual(values[0], values[2], "No new state is offered after the stop marker")
        wait(Path(simulator.profile["finished"]).exists)
        wait(lambda: simulator.claims() == 9 == len(simulator.rows()))

    def test_tool_catches_an_under_claim_and_a_dropped_receipt(self):
        simulator = self.simulator(under_claim=1)
        Path(simulator.profile["start"]).touch()
        with simulator.connect() as connection:
            sealed = [("native-melsec-mc/D:" + str(i), melsec_read(connection, i)) for i in range(3)]
        wait(lambda: len(simulator.rows()) == 3 and simulator.claims() == 2)
        rows = simulator.rows()
        self.assertTrue(count(rows, sealed)["passed"])
        self.assertFalse(count(rows, sealed, simulator.claims())["passed"])
        dropped = count(rows, sealed, len(rows), drop=2)
        self.assertFalse(dropped["passed"])
        self.assertEqual(dropped["lost_after_seal"], 1)

    def test_far_side_slow_then_refusing(self):
        # Windows are fractions of the run: slow for 0-0.5 s, refusing for 0.5-1.0 s.
        simulator = self.simulator(run_seconds="10", faults=[
            dict(at=0.0, fraction=0.05, mode="slow", delay_ms=150), dict(at=0.05, fraction=0.05, mode="refuse")])
        Path(simulator.profile["start"]).touch()
        def until(seconds):
            time.sleep(max(0, started + seconds - time.monotonic()))
        with simulator.connect() as connection:
            started = time.monotonic()
            melsec_read(connection, 0)
            self.assertGreaterEqual(time.monotonic() - started, 0.15)
            until(0.7)
            with self.assertRaises(ConnectionError):
                melsec_read(connection, 0)
        with self.assertRaises(ConnectionError):
            with simulator.connect() as connection:
                melsec_read(connection, 0)
        until(1.3)
        with simulator.connect() as connection:
            melsec_read(connection, 1)
        wait(lambda: len(simulator.rows()) == 2 == simulator.claims())

    def test_exhausted_witness_budget_stops_the_simulator(self):
        simulator = self.simulator(ledger_bytes=300)
        Path(simulator.profile["start"]).touch()
        with simulator.connect() as connection:
            with self.assertRaises(ConnectionError):
                for _ in range(100):
                    melsec_read(connection, 0)
        self.assertEqual(simulator.child.wait(5), 1)
        self.assertIn("sent witness failed", simulator.child.stderr.read())
        self.assertLessEqual((self.root / "sent.jsonl").stat().st_size, 300)


class Dnp3(unittest.TestCase):
    EVENTS = bytes([60, 2, 6, 60, 3, 6, 60, 4, 6])

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def test_default_integrity_answer_is_unchanged_without_a_profile(self):
        child = subprocess.Popen([sys.executable, str(ROOT / "connectors/native-dnp3/simulate.py"), "0"],
                                 stdout=subprocess.PIPE, text=True)
        try:
            port = int(child.stdout.readline().rsplit(":", 1)[1])
            with socket.create_connection(("127.0.0.1", port), timeout=5) as connection:
                dnp3_request(connection, bytes([0xc0, 1, 60, 1, 6]))
                self.assertEqual(receive(connection, 35), bytes.fromhex(
                    "05641a4401000a00af5d" "c0c08100001e01000000010100000001" "70f1" "0200010181" "e79b"))
        finally:
            child.kill()
            child.wait(5)
            child.stdout.close()

    def test_many_points_span_segments_and_retained_events_are_replays(self):
        simulator = Simulator("native-dnp3", self.root, points=300, address_prefix="analog:",
                              channel=dict(protocol=dict(namespace="dnp3"), encoding="json"))
        self.addCleanup(simulator.stop)
        Path(simulator.profile["start"]).touch()
        sealed = []
        with simulator.connect() as connection:
            dnp3_request(connection, bytes([0xc0, 1, 60, 1, 6]))
            sealed += dnp3_values(dnp3_response(connection))
            for sequence in (1, 2):  # Unconfirmed: the outstation re-sends the same events.
                dnp3_request(connection, bytes([0xc0 | sequence, 1]) + self.EVENTS)
                response = dnp3_response(connection)
                self.assertTrue(response[0] & 0x20, "Events request an application confirmation")
                sealed += dnp3_values(response)
            Path(simulator.profile["stop"]).touch()
            time.sleep(0.05)
            dnp3_request(connection, bytes([0xc3, 1]) + self.EVENTS)
            sealed += dnp3_values(dnp3_response(connection))  # Still pending: replayed again.
            dnp3_request(connection, bytes([0xc3, 0]))
            dnp3_request(connection, bytes([0xc4, 1]) + self.EVENTS)
            self.assertEqual(dnp3_values(dnp3_response(connection)), [], "No new event after stop")
        wait(Path(simulator.profile["finished"]).exists)
        wait(lambda: simulator.claims() == len(simulator.rows()) == 1200)
        rows = simulator.rows()
        names = [("native-dnp3/" + channel, value) for channel, value in sealed]
        self.assertEqual([(r["channel"], r["value"]) for r in rows], names)
        self.assertEqual([r["replayed"] for r in rows], [False] * 600 + [True] * 600)
        self.assertTrue(count(rows, names, simulator.claims())["passed"])
        dropped = count(rows, names, simulator.claims(), drop=7)
        self.assertEqual((dropped["passed"], dropped["lost_after_seal"]), (False, 1))


class ClaimsPublication(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        profile = dict(source="s", points=1, address_prefix="D:", channel={},
                       control_poll_seconds=0.01, run_seconds="1",
                       ledger=str(self.root / "sent"), ledger_bytes=200_000,
                       inventory=str(self.root / "inventory"), start=str(self.root / "start"),
                       stop=str(self.root / "stop"), finished=str(self.root / "finished"),
                       claims=str(self.root / "claims.json"))
        (self.root / "profile").write_text(json.dumps(profile))
        (self.root / "start").touch()
        self.stress = FIXTURE["Stress"](self.root / "profile")
        self.addCleanup(self.stress.ledger.close)
        self.stress.checkpoint()

    def sharing_denied(self, reader):
        replace = Path.replace
        def sharing_replace(source, destination):
            if destination == self.root / "claims.json" and not reader.closed:
                raise PermissionError(13, "Windows reader denies delete sharing", str(destination))
            return replace(source, destination)
        return patch.object(Path, "replace", sharing_replace)

    def test_open_reader_defers_checkpoints_then_publishes_exact_count(self):
        # POSIX allows replacement of an open file; force the Windows sharing rule
        # for the entire lifetime of this real reader, independent of OS/timing.
        with (self.root / "claims.json").open() as reader, self.sharing_denied(reader):
            for generation in range(24):
                self.stress.sent("D:0", generation, generation)
                self.stress.checkpoint()
            self.stress.finish()
            self.assertEqual(json.load(reader), {"sent": 0})
            self.assertEqual(json.loads((self.root / "claims.json.pending").read_text()), {"sent": 24})
            self.assertFalse((self.root / "finished").exists())
            reader.close()
            self.stress.checkpoint()
        self.assertTrue((self.root / "finished").exists())
        self.assertEqual(json.loads((self.root / "claims.json").read_text()), {"sent": 24})
        self.assertEqual(len((self.root / "sent").read_text().splitlines()), 24)
        self.assertFalse((self.root / "claims.json.pending").exists())
        self.stress.close()

    def test_close_retries_pending_publication(self):
        with (self.root / "claims.json").open() as reader, self.sharing_denied(reader):
            self.stress.sent("D:0", 1, 1)
            self.stress.checkpoint()
        self.stress.close()
        self.assertEqual(json.loads((self.root / "claims.json").read_text()), {"sent": 1})

    def test_final_publish_denied_fails_plainly_and_keeps_pending_count(self):
        with (self.root / "claims.json").open() as reader, self.sharing_denied(reader):
            self.stress.sent("D:0", 1, 1)
            with self.assertRaisesRegex(SystemExit, "claims final publish failed"):
                self.stress.close()
        self.assertTrue(self.stress.ledger.file.closed)
        self.assertEqual(json.loads((self.root / "claims.json.pending").read_text()), {"sent": 1})


class Bounded(unittest.TestCase):
    def test_a_month_of_generations_keeps_memory_per_point_and_the_ledger_within_budget(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "start").touch()
            profile = dict(source="s", points=2, address_prefix="D:", channel={}, period_seconds=1.0,
                           control_poll_seconds=3600, run_seconds="1", ledger=str(root / "sent"), ledger_bytes=200_000,
                           inventory=str(root / "inventory"), start=str(root / "start"), stop=str(root / "stop"),
                           finished=str(root / "finished"), claims=str(root / "claims"))
            (root / "profile").write_text(json.dumps(profile))
            stress = FIXTURE["Stress"](root / "profile")
            try:
                month = 31 * 86400
                with self.assertRaisesRegex(SystemExit, "byte budget"):
                    for generation in range(month):
                        for address in ("D:0", "D:1"):
                            stress.sent(address, generation % 65536, generation)
                            stress.sent(address, generation % 65536, generation)
                        self.assertLessEqual(len(stress.highest), 2)
            finally:
                stress.close()
            self.assertLessEqual((root / "sent").stat().st_size, 200_000)
            self.assertEqual(json.loads((root / "claims").read_text())["sent"],
                             len((root / "sent").read_text().splitlines()))


if __name__ == "__main__":
    unittest.main()
