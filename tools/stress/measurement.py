"""Sample only the owned collector tree using psutil's portable process API."""
import time
import os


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

    def sample(self, collector, artifacts):
        memory_guard(self.psutil, self.policy["minimum_free_bytes"])
        now = time.monotonic()
        interval = now - self.last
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
                self.previous[identity] = total
                active.add(identity)
                memory = process.memory_info()
                row = totals.setdefault(role, dict(rss_bytes=0, cpu_percent=0.0, cpu_seconds=0.0, interval_seconds=interval))
                row["rss_bytes"] += max(memory.rss, getattr(memory, "peak_wset", memory.rss))
                row["cpu_percent"] += elapsed_cpu / interval * self.policy["cpu_percent_scale"]
                row["cpu_seconds"] += elapsed_cpu
            except self.psutil.NoSuchProcess:
                continue  # A captured package exited between enumeration and sample.
        self.previous = {key: value for key, value in self.previous.items() if key in active}
        self.last = now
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
