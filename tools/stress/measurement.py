"""Sample only the owned collector tree using psutil's portable process API."""
import time
import os
import json


def cache_open(path):
    if os.name != "nt":
        return path.open("rb")
    import _winapi
    import msvcrt
    # Win32 format constants: GENERIC_READ, FILE_SHARE_READ|WRITE|DELETE,
    # OPEN_EXISTING. Python io.open discards winerror, so use the standard
    # library Win32 binding to retain the exact replacement failure code.
    handle = _winapi.CreateFile(str(path), 0x80000000, 0x1 | 0x2 | 0x4, 0, 3, 0, 0)
    try:
        descriptor = msvcrt.open_osfhandle(handle, os.O_RDONLY | os.O_BINARY)
    except BaseException:
        _winapi.CloseHandle(handle)
        raise
    try:
        return os.fdopen(descriptor, "rb")
    except BaseException:
        os.close(descriptor)
        raise


def snapshot(path, policy):
    """Read an atomic cache, retrying only Windows replacement sharing failures.

    MoveFileEx can leave the replaced name briefly delete-pending (ERROR_ACCESS_DENIED)
    or shared (ERROR_SHARING_VIOLATION). Neither means a partial JSON file. Bound the
    wait; permanent ACL errors and all other faults still fail the measurement.
    """
    for attempt in range(policy["snapshot_read_attempts"]):
        try:
            with cache_open(path) as source:
                data = source.read(policy["maximum_line_bytes"] + 1)
            if len(data) > policy["maximum_line_bytes"]:
                raise RuntimeError("Operations snapshot exceeds measurement input budget")
            return json.loads(data.decode("utf-8"))
        except PermissionError as error:
            if (getattr(error, "winerror", None) not in (5, 32)
                    or attempt + 1 == policy["snapshot_read_attempts"]):
                raise
            time.sleep(policy["snapshot_read_retry_seconds"])


def normalized(path):
    return os.path.normcase(os.path.abspath(path.removeprefix("\\\\?\\")))


def memory_guard(psutil, minimum):
    available = psutil.virtual_memory().available
    if available < minimum:
        raise RuntimeError(f"Low memory: {available} bytes free, requires {minimum}; stopped, no automatic restart")


class BudgetExceeded(RuntimeError):
    def __init__(self, totals, owner="Collector"):
        super().__init__(owner + " exceeds the declared memory/CPU budget")
        self.totals = totals


class Meter:
    def __init__(self, psutil, policy, output):
        self.psutil, self.policy, self.output = psutil, policy, output
        self.previous = {}
        self.peaks = {}
        self.last = time.monotonic()
        self.rates = {}

    def sample(self, collector, artifacts):
        memory_guard(self.psutil, self.policy["minimum_free_bytes"])
        now = time.monotonic()
        interval = now - self.last
        # Process CPU time moves in clock ticks (10 ms on Linux, about 16 ms on Windows). Over a
        # window much shorter than the declared poll interval, as when the run loop samples
        # again right after a restart's start-up observation, one tick reads as several hundred
        # percent. Such a sample measures memory as usual, keeps the last CPU rates, and leaves
        # its CPU time to the next sample, whose window is at least one poll interval: no CPU
        # time is dropped and none is counted twice.
        short = interval < self.policy["poll_seconds"]
        root = self.psutil.Process(collector.process.pid)
        children = root.children(recursive=True)
        if len(children) > self.policy["maximum_processes"]:
            raise RuntimeError("Owned process count exceeds measurement budget")
        totals = {}
        active = set()
        for process in [root, *children]:
            try:
                role = "collector" if process.pid == root.pid else artifacts.get(normalized(process.exe()))
                if role is None:
                    # Interpreted packages declare their artifact in argv; never record argv.
                    arguments = {normalized(arg) for arg in process.cmdline() if arg}
                    role = next((name for path, name in artifacts.items() if path in arguments), "unclassified-package")
                identity = (process.pid, process.create_time())
                cpu = process.cpu_times()
                total = cpu.user + cpu.system
                elapsed_cpu = max(0, total - self.previous.get(identity, total))
                if not short or identity not in self.previous:
                    self.previous[identity] = total
                active.add(identity)
                memory = process.memory_info()
                row = totals.setdefault(role, dict(rss_bytes=0, cpu_percent=0.0, cpu_seconds=0.0, interval_seconds=interval))
                row["rss_bytes"] += max(memory.rss, getattr(memory, "peak_wset", memory.rss))
                if short:
                    row["cpu_percent"] = self.rates.get(role, 0.0)
                else:
                    row["cpu_percent"] += elapsed_cpu / interval * self.policy["cpu_percent_scale"]
                    row["cpu_seconds"] += elapsed_cpu
            except self.psutil.NoSuchProcess:
                continue  # A captured package exited between enumeration and sample.
        self.previous = {key: value for key, value in self.previous.items() if key in active}
        if not short:
            self.last = now
            self.rates = {role: row["cpu_percent"] for role, row in totals.items()}
        totals["runtime"] = {key: sum(row[key] for row in totals.values())
                             for key in ("rss_bytes", "cpu_percent", "cpu_seconds")}
        totals["runtime"]["interval_seconds"] = interval
        for role, row in totals.items():
            peak = self.peaks.setdefault(role, dict(rss_bytes=0, cpu_percent=0.0))
            for key in ("rss_bytes", "cpu_percent"):
                peak[key] = max(peak[key], row[key])
        budget = self.policy["budget"]
        own = totals.get("collector", {})
        if own.get("rss_bytes", 0) > budget["collector_peak_bytes"] or own.get("cpu_percent", 0) > budget["collector_cpu_percent"]:
            raise BudgetExceeded(totals)
        whole = totals["runtime"]
        if whole["rss_bytes"] > budget["runtime_peak_bytes"] or whole["cpu_percent"] > budget["runtime_cpu_percent"]:
            raise BudgetExceeded(totals, "Owned runtime")
        return totals


def suspend_tree(psutil, child):
    """Borrow process pause/resume; never select processes by name or machine-wide scan."""
    root = psutil.Process(child.process.pid)
    processes = root.children(recursive=True) + [root]
    paused = []
    try:
        for process in processes:
            process.suspend()
            paused.append(process)
    except BaseException:
        resume(paused, psutil)
        raise
    return paused


def resume(processes, psutil):
    for process in reversed(processes):
        try:
            process.resume()
        except psutil.NoSuchProcess:
            pass
