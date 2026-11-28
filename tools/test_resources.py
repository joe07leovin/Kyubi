"""Host-wide admission for network-capable checks; compilation remains independent.

The smoke/storage OS lease is shared across checkouts. Never remove its file: an
unlinked/replaced lock would let another process lock a different inode. No test or
network operation is retried; only admission waits, within the configured budget.
"""
from contextlib import ExitStack, contextmanager
import errno
import math
from pathlib import Path
import time
import tomllib

if __package__:
    from .smoke.storage import lease
else:
    from smoke.storage import lease

POLICY_FILE = Path(__file__).with_name("build-budget.toml")


def settings(path=None):
    policy = tomllib.loads(Path(path or POLICY_FILE).read_text(encoding="utf-8"))["test_resources"]
    if not isinstance(policy, dict):
        raise ValueError("test_resources must be a settings table")
    for name in ("wait_seconds", "poll_seconds"):
        value = policy[name]
        if type(value) not in (int, float) or not math.isfinite(value) or value <= 0:
            raise ValueError(f"test_resources.{name} must be finite and positive")
    if policy["poll_seconds"] > policy["wait_seconds"]:
        raise ValueError("test-resource polling exceeds its admission deadline")
    parallel = policy["parallel_steps"]
    if not isinstance(parallel, list) or any(not isinstance(v, str) or not v for v in parallel):
        raise ValueError("test_resources.parallel_steps must name check steps")
    lock = policy["lock_file"]
    if not isinstance(lock, str) or not lock:
        raise ValueError("test_resources.lock_file must name a host-wide file")
    lock = Path(lock).expanduser()
    if not lock.is_absolute():
        raise ValueError("test-resource lease must be absolute, shared across checkouts")
    return policy, lock


@contextmanager
def phase(title, policy_file=None):
    """One network-capable phase per host user, with no stale-PID lease takeover."""
    policy, lock = settings(policy_file)
    if title in policy["parallel_steps"]:
        yield
        return
    lock.parent.mkdir(parents=True, exist_ok=True)
    if lock.is_symlink():
        raise ValueError("test-resource lease refuses a symbolic link")
    # Distinguish an inaccessible file from a busy native byte/flock lease before
    # bounded admission waiting; a permissions error must not consume that budget.
    with lock.open("a+b"):
        pass
    until = time.monotonic() + policy["wait_seconds"]
    waiting = False
    with ExitStack() as held:
        while True:
            try:
                held.enter_context(lease(lock))
                break
            except OSError as error:
                if error.errno not in (errno.EACCES, errno.EAGAIN):
                    raise
                remaining = until - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError(f"shared network-test admission expired for {title}") from error
                if not waiting:
                    print(f"Waiting for shared network-test lease: {title}", flush=True)
                    waiting = True
                time.sleep(min(policy["poll_seconds"], remaining))
        if waiting:
            print(f"Acquired shared network-test lease: {title}", flush=True)
        yield
