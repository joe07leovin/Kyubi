"""Isolated Unix rehearsal: live browse -> bulk -> Excel -> pattern -> MQTT -> WAL.
Requires the pinned requirements and local Mosquitto tools; never uses Docker.
"""
import argparse
import json
import os
import pty
import pwd
import tty
from pathlib import Path
import select
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import warnings
from openpyxl import load_workbook
from prepare import prepare, ROOT
from terminal import Terminal


def port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def ready(process, token, path, within=30, background=False):
    deadline = time.monotonic() + within
    data = bytearray()
    while time.monotonic() < deadline:
        if select.select([process.stdout], [], [], max(0, deadline-time.monotonic()))[0]:
            part = os.read(process.stdout.fileno(), 65536)
            if not part:
                break
            data.extend(part)
            if token in data:
                path.write_bytes(data)
                if background:
                    def drain_log():
                        with path.open("ab") as stream:
                            while part := os.read(process.stdout.fileno(),65536):
                                stream.write(part);stream.flush()
                    threading.Thread(target=drain_log,daemon=True).start()
                return
    path.write_bytes(data)
    raise RuntimeError(f"not ready: {token!r}; see {path}")


def edit_book(path, source_only):
    warnings.simplefilter("ignore", UserWarning)
    book = load_workbook(path)
    tech = book["Technical"]
    headers = [c.value for c in tech[1]]
    addresses = {r[0].value:r[headers.index("address")].value for r in list(tech.rows)[1:] if r[0].value}
    tags = book["Tags"]
    header_row = next(r for r in tags.iter_rows() if any(c.value == "Use it?" for c in r))
    names = [c.value for c in header_row]
    key, answer = names.index("PLC tag"), names.index("Use it?")
    counts = {"Yes":0,"No":0,"Not sure":0}
    for row in tags.iter_rows(min_row=header_row[0].row+1):
        address = addresses.get(row[key].value)
        if address is None:
            continue
        status = "No" if address.endswith(".spare") else "Not sure" if address.endswith(".ambiguous") or (source_only and "U300." in address) else "Yes"
        row[answer].value = status
        counts[status] += 1
    assert counts == ({"Yes":13,"No":2,"Not sure":15} if source_only else {"Yes":26,"No":2,"Not sure":2}), counts
    assert all(row[2].value == "Yes" for row in list(book["Collection"].rows)[1:])
    book.save(path)


def run(binary, out):
    commands = {}
    for tool in ("mosquitto", "mosquitto_passwd", "mosquitto_sub"):
        commands[tool] = shutil.which(tool)
        if not commands[tool]:
            raise RuntimeError(f"missing {tool}; install local Mosquitto tools")
    plc_port, broker_port = port(), port()
    demo = prepare(out/"demo", 2, plc_port, broker_port)
    broker = out/"broker"
    broker.mkdir()
    passwd = broker/"passwd"
    os.chown(broker,-1,pwd.getpwuid(os.stat(broker).st_uid).pw_gid)
    subprocess.run([commands["mosquitto_passwd"], "-c", "-b", str(passwd), "kyubi", "kyubi-dev"], check=True)
    subprocess.run([commands["mosquitto_passwd"], "-b", str(passwd), "kairos", "kairos-dev"], check=True)
    shutil.copyfile(ROOT/"docs/kokonoe/acl", broker/"acl")
    config = broker/"mosquitto.conf"
    config.write_text(f"listener {broker_port} 127.0.0.1\nallow_anonymous false\npassword_file {passwd}\nacl_file {broker/'acl'}\npersistence false\n")
    env = dict(os.environ, TERM="xterm-256color", LANG="en_US.UTF-8", NO_COLOR="1", KYUBI_MQTT_USERNAME="kyubi", KYUBI_MQTT_PASSWORD="kyubi-dev")
    prefix = [str(binary), "--config", str(demo/"channels.toml"), "--state", str(demo/"state")]
    counter = 0
    def call(args):
        nonlocal counter
        counter += 1
        result = subprocess.run(prefix+args, env=env, capture_output=True, text=True, timeout=30)
        (out/f"{counter:02}-{'-'.join(args[:2])}.log").write_text(result.stdout+result.stderr)
        if result.returncode:
            raise RuntimeError(result.stdout+result.stderr)
        return result.stdout
    children = []
    terminal = None
    collector = None
    subscriber = None
    try:
        mosquitto = subprocess.Popen([commands["mosquitto"], "-c", str(config), "-v"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        children.append(mosquitto)
        ready(mosquitto, b"running", out/"broker-start.log", background=True)
        simulator = subprocess.Popen([sys.executable, str(Path(__file__).with_name("simulator.py")), "--signals", str(demo/"signals.json"), "--port", str(plc_port), "--phase-seconds", "2"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        children.append(simulator)
        ready(simulator, b"READY:", out/"simulator-start.log", background=True)
        terminal = Terminal(prefix+["workspace", "open", "--by", "rehearsal"], out, env)
        terminal.wait("Choose a configured connection")
        terminal.send("\r")
        terminal.wait("Metadata snapshot: 30 variables")
        terminal.send("*")
        terminal.wait("30 filtered rows selected explicitly")
        terminal.send("b")
        terminal.wait("Bulk: 30 selected")
        terminal.send("\r")
        terminal.wait("Confirm selected rows")
        terminal.send("y")
        terminal.wait("Enable collection on 30 selected rows")
        terminal.send("s")
        terminal.wait("Draft saved; nothing activated")
        terminal.quit()
        terminal = None
        first = out/"source-review.xlsx"
        call(["workspace", "export-book", "--out", str(first)])
        edit_book(first, True)
        call(["workspace", "import-book", str(first), "--save"])
        terminal = Terminal(prefix+["workspace", "open", "--by", "rehearsal"], out, env)
        terminal.wait("Retained metadata snapshot")
        terminal.send("/")
        terminal.wait("Search metadata")
        terminal.send("U200.TK-201\r")
        terminal.wait("Signals 1 / 2", absent="Search metadata")
        terminal.send("t")
        terminal.wait("Reviewed equipment patterns")
        terminal.send("\r")
        terminal.wait("Store reviewed pattern")
        terminal.send("tank-v1\r")
        terminal.wait("Reviewed pattern tank-v1 stored separately")
        terminal.send("/")
        terminal.wait("Search metadata")
        terminal.send(b"\x7f"*len("U200.TK-201")+b"U300.TK-301\r")
        terminal.wait("Signals 1 / 2", absent="Search metadata")
        terminal.send("t")
        terminal.wait("Reviewed equipment patterns")
        terminal.send(b"\x1b[B\r")
        terminal.wait("Semantic proposals")
        terminal.send("y")
        terminal.wait("semantic proposals accepted as Not sure")
        terminal.send("s")
        terminal.wait("Draft saved; nothing activated")
        terminal.quit()
        terminal = None
        saved = json.loads((demo/"state/workspace-draft.json").read_text())
        assert len(saved["collection"]["devices"][0]["channels"]) == 30
        assert all(c["enabled"] for c in saved["collection"]["devices"][0]["channels"])
        final = out/"final-review.xlsx"
        call(["workspace", "export-book", "--out", str(final)])
        edit_book(final, False)
        call(["workspace", "import-book", str(final), "--yes", "--by", "rehearsal"])
        tree = call(["model", "show"])
        assert "unit u200" in tree and "unit u300" in tree
        sub_master,sub_slave=pty.openpty()
        tty.setraw(sub_slave)
        subscriber = subprocess.Popen([commands["mosquitto_sub"], "-d", "-h", "127.0.0.1", "-p", str(broker_port), "-u", "kairos", "-P", "kairos-dev", "-t", "kokonoe/#", "-t", "spBv1.0/plant/#", "-F", "%t %p"], stdout=sub_slave, stderr=sub_slave)
        os.close(sub_slave)
        subscriber.stdout=os.fdopen(sub_master,"rb",buffering=0)
        ready(subscriber, b"SUBACK", out/"subscriber-start.log")
        mqtt = (out/"mqtt.raw").open("wb")
        offline=threading.Event()
        def drain():
            pending=b""
            while True:
                try:chunk=os.read(subscriber.stdout.fileno(),65536)
                except OSError:break
                if not chunk:break
                mqtt.write(chunk);mqtt.flush();pending+=chunk
                while b"\n" in pending:
                    line,pending=pending.split(b"\n",1)
                    if line.startswith(b"spBv1.0/plant/NDEATH/"):offline.set()
        reader = threading.Thread(target=drain, daemon=True)
        reader.start()
        collector = subprocess.Popen(prefix+["run"], env=env, stdout=(out/"run.log").open("w"), stderr=subprocess.STDOUT)
        time.sleep(12)  # Deliberate fixed short observation, not a soak test.
        assert collector.poll() is None, "collector exited during observation"
        assert simulator.poll() is None and mosquitto.poll() is None
        started = time.monotonic()
        collector.send_signal(signal.SIGINT)
        collector.wait(timeout=25)
        stop = time.monotonic()-started
        assert collector.returncode == 0
        assert offline.wait(3), "observer did not receive Sparkplug NDEATH"
        subscriber.terminate()
        subscriber.wait(timeout=5)
        reader.join(timeout=2)
        mqtt.close()
        subscriber.stdout.close()
        raw = (out/"mqtt.raw").read_bytes()
        assert all(token in raw for token in [b"/NBIRTH/", b"/DBIRTH/", b"/DDATA/", b"/NDEATH/"])
        topics = set()
        phases = set()
        for line in raw.splitlines():
            if line.startswith(b"kokonoe/"):
                topic, _, payload = line.partition(b" ")
                json.loads(payload)
                topics.add(topic.decode())
                if b"/phase/" in topic:
                    phases.add(payload.decode())
        assert len(topics) == 26, len(topics)
        assert len(phases) >= 2
        verified = call(["verify"])
        assert "Hash chain: OK" in verified
        result = {"discovered":30, "collected":30, "mapped_and_published":26, "template_roles":2, "json_topics":len(topics), "stop_seconds":round(stop,3), "wal_verified":True, "evidence":str(out)}
        (out/"result.json").write_text(json.dumps(result, indent=2)+"\n")
        return result
    finally:
        if terminal is not None:
            terminal.close()
        for process in [collector, subscriber, *reversed(children)]:
            if process is not None and process.poll() is None:
                process.terminate()
                try:process.wait(timeout=5)
                except subprocess.TimeoutExpired:process.kill();process.wait()

if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--bin", type=Path, default=ROOT/"target/debug/kyubi")
    p.add_argument("--out", type=Path)
    args = p.parse_args()
    out = args.out.resolve() if args.out else Path(tempfile.mkdtemp(prefix="kyubi-batch-rehearsal-"))
    if args.out:
        out.mkdir(parents=True, exist_ok=False)
    try:
        print(json.dumps(run(args.bin.resolve(), out), indent=2))
    except BaseException:
        print("Failed rehearsal evidence: " + str(out), file=sys.stderr)
        raise
    else:
        if not args.out:
            shutil.rmtree(out)
