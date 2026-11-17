"""Generic owned loopback server lifecycle; protocol codecs live beside each adapter."""
import asyncio
import json
from pathlib import Path
import runpy
import sys
import time
import tomllib

ROOT = Path(__file__).resolve().parents[3]
ACTIVE = []


class Stress:
    """Owned stress profile: passive sent witness, start/stop markers, far-side faults as data.

    The simulator reports what it actually wrote; the witness never changes an answer.
    Memory is one highest generation per (address, lane); the ledger has a byte budget.
    """

    def __init__(self, path):
        profile = json.loads(Path(path).read_text(encoding="utf-8"))
        self.profile = profile
        writer = runpy.run_path(str(ROOT / "tools/stress/witness.py"))["Witness"]
        self.ledger = writer(Path(profile["ledger"]), profile["ledger_bytes"])
        self.addresses = [profile["address_prefix"] + str(profile.get("first_index", 0) + i)
                          for i in range(profile["points"])]
        self.selected = set(self.addresses)
        inventory = [dict(profile["channel"], address=a) for a in self.addresses]
        Path(profile["inventory"]).write_text(json.dumps(inventory), encoding="utf-8")
        self.run_seconds = float(profile["run_seconds"])
        self.highest, self.final = {}, {}
        self.attempts = 0
        self.born = time.monotonic()
        self.started = None
        self.frozen = None
        self.finished = False
        self.checked = self.saved = 0.0
        self.publish_pending = False

    def points(self):
        return json.dumps(self.addresses, separators=(",", ":"))

    def measuring(self):
        if self.started is None and Path(self.profile["start"]).exists():
            self.started = time.monotonic()
        return self.started is not None

    def stopping(self):
        """True once the owned stop marker exists; checked at the control poll interval."""
        now = time.monotonic()
        if self.frozen is None and now - self.checked >= self.profile["control_poll_seconds"]:
            self.checked = now
            if Path(self.profile["stop"]).exists():
                self.frozen = self.tick() if "period_seconds" in self.profile else 0
        return self.frozen is not None

    def tick(self):
        return int((time.monotonic() - self.born) / self.profile["period_seconds"])

    def generation(self):
        """Value generation from the declared period; it stops advancing at the stop marker."""
        return self.frozen if self.stopping() else self.tick()

    def fault(self):
        if not self.measuring():
            return None
        at = (time.monotonic() - self.started) / self.run_seconds
        return next((f for f in self.profile.get("faults", []) if f["at"] <= at < f["at"] + f["fraction"]), None)

    def refusing(self):
        fault = self.fault()
        return fault is not None and fault["mode"] == "refuse"

    async def answer(self):
        """Gate one answer: False closes the connection (refusal), slow windows delay it."""
        fault = self.fault()
        if fault is None:
            return True
        if fault["mode"] == "slow":
            await asyncio.sleep(fault["delay_ms"] / 1000)
            return True
        if fault["mode"] == "refuse":
            return False
        raise ValueError("Unknown declared far-side fault: " + fault["mode"])

    def sent(self, address, value, generation, lane=None):
        """Witness one value already written to the peer. Unselected addresses are not offered."""
        if address not in self.selected or not self.measuring():
            return
        key = (address, lane)
        replayed = key in self.highest and generation <= self.highest[key]
        try:
            self.ledger.sent(self.profile["source"] + "/" + address, value, replayed)
        except Exception as error:
            # An incomplete witness must stop the fixture and so fail the run, never hide a send.
            raise SystemExit(f"Simulator sent witness failed: {error}") from error
        self.highest[key] = max(generation, self.highest.get(key, generation))
        self.attempts += 1
        # Polled state: finished once every point re-answered its frozen value (data).
        if self.frozen is not None and "finish_repeats" in self.profile and generation == self.frozen:
            self.final[address] = self.final.get(address, 0) + 1
            if len(self.final) == len(self.selected) and min(self.final.values()) >= self.profile["finish_repeats"]:
                self.finish()
        now = time.monotonic()
        if self.finished or now - self.saved >= self.profile["control_poll_seconds"]:
            self.checkpoint()

    def finish(self):
        if not self.finished:
            self.finished = True
            self.checkpoint()

    def checkpoint(self, final=False):
        """Flush sends and publish the claimed count atomically (under_claim is a negative check)."""
        self.ledger.flush()
        claims = Path(self.profile["claims"])
        pending = claims.with_name(claims.name + ".pending")
        pending.write_text(json.dumps({"sent": self.attempts - self.profile.get("under_claim", 0)}), encoding="utf-8")
        self.publish_pending = True
        try:
            pending.replace(claims)
        except PermissionError as error:
            # Windows readers can temporarily deny replacement. Keep the pending file;
            # the next checkpoint refreshes it with all sends since the last publication.
            if final:
                raise SystemExit(f"Simulator claims final publish failed: {error}") from error
            return
        self.publish_pending = False
        self.saved = time.monotonic()
        if self.finished:
            Path(self.profile["finished"]).touch()

    def close(self):
        try:
            self.checkpoint(final=True)
        finally:
            self.ledger.close()


def active():
    """The owned stress profile of this simulator process, or None outside a stress run."""
    return ACTIVE[0] if ACTIVE else None


def arguments(script):
    policy = tomllib.loads(Path(script).with_name('policy.toml').read_text())
    rest = sys.argv[2:]
    if "--stress" in rest:
        at = rest.index("--stress")
        ACTIVE.append(Stress(rest[at + 1]))
        del rest[at:at + 2]
    return policy, int(sys.argv[1]), Path(rest[0]) if rest else None


async def tcp(handler, script):
    policy, port, control = arguments(script)
    stress = active()
    async def connection(reader, writer):
        try:
            if stress is None or not stress.refusing():
                await handler(reader, writer, policy, control)
        except (asyncio.IncompleteReadError, ConnectionError, ValueError, IndexError):
            pass
        finally:
            if stress is not None:
                stress.checkpoint()  # A closed peer can receive nothing more: the claim is final.
            writer.close()
            try:
                await writer.wait_closed()
            except ConnectionError:
                pass
    server = await asyncio.start_server(connection, '127.0.0.1', port, limit=policy['frame_bytes'])
    if stress is not None:
        print('POINTS ' + stress.points(), flush=True)
    print('READY 127.0.0.1:'+str(server.sockets[0].getsockname()[1]), flush=True)
    async def checkpoints():
        # Retry even when the last peer closed and no more sends will trigger a save.
        while True:
            await asyncio.sleep(stress.profile["control_poll_seconds"])
            if stress.publish_pending:
                try:
                    stress.checkpoint()
                except Exception as error:
                    raise SystemExit(f"Simulator claims retry failed: {error}") from error

    publisher = asyncio.create_task(checkpoints()) if stress is not None else None
    try:
        async with server:
            await server.serve_forever()
    finally:
        if publisher is not None:
            publisher.cancel()
            await asyncio.gather(publisher, return_exceptions=True)
        if stress is not None:
            stress.close()


async def udp(handler, script):
    policy, port, control = arguments(script)
    class Peer(asyncio.DatagramProtocol):
        def connection_made(self, transport):
            self.transport = transport
        def datagram_received(self, data, address):
            try:
                if len(data) > policy['frame_bytes']:
                    return
                response = handler(data, policy, control)
                if response is not None:
                    self.transport.sendto(response, address)
            except (ValueError, IndexError, OverflowError):
                pass
    transport, _ = await asyncio.get_running_loop().create_datagram_endpoint(Peer, local_addr=('127.0.0.1', port))
    print('READY 127.0.0.1:'+str(transport.get_extra_info('sockname')[1]), flush=True)
    try:
        await asyncio.Future()
    finally:
        transport.close()


def mode(control):
    return control.read_text().strip() if control and control.exists() else 'ready'
