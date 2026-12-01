"""A real PostgreSQL server for the per-major conformance test, from one installed major's bin
folder: `real_server.py <bin_dir> <port> [<ssl_dir>]`. With an ssl folder holding server.crt and
server.key the server speaks TLS with that certificate (the TLS proofs, tests/it/tls_walk.rs). Prints `READY 127.0.0.1:<port>`, serves until stdin
closes, then stops and removes everything it made. Owner login `owner`/`owner-pass` over TCP
(scram-sha-256), database `example`. Nothing else is created.
"""
import os
import shutil
import subprocess
import sys
import tempfile


def as_owner(argv):
    """PostgreSQL refuses to run as root; on such a box, run as the postgres user."""
    if hasattr(os, "geteuid") and os.geteuid() == 0:
        return ["runuser", "-u", "postgres", "--"] + argv
    return argv


def main():
    bin_dir, port = sys.argv[1], sys.argv[2]
    ssl_dir = sys.argv[3] if len(sys.argv) > 3 else None
    tool = lambda name: os.path.join(bin_dir, name)
    work = tempfile.mkdtemp(prefix="kyubi-pg-major-")
    root = hasattr(os, "geteuid") and os.geteuid() == 0
    if root:
        shutil.chown(work, "postgres")
    data = os.path.join(work, "data")
    secret = os.path.join(work, "owner-pass")
    with open(secret, "w") as f:
        f.write("owner-pass\n")
    if root:
        shutil.chown(secret, "postgres")
    quiet = dict(stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    try:
        subprocess.run(as_owner([tool("initdb"), "-D", data, "-U", "owner", "--pwfile", secret,
                                 "--auth-local=trust", "--auth-host=scram-sha-256"]), **quiet)
        options = f"-p {port} -c listen_addresses=127.0.0.1 -k {work}"
        if ssl_dir:
            # The key must belong to the server's user and be private to it.
            for name in ("server.crt", "server.key"):
                copy = os.path.join(work, name)
                shutil.copyfile(os.path.join(ssl_dir, name), copy)
                os.chmod(copy, 0o600)
                if root:
                    shutil.chown(copy, "postgres")
            options += (f" -c ssl=on -c ssl_cert_file={os.path.join(work, 'server.crt')}"
                        f" -c ssl_key_file={os.path.join(work, 'server.key')}")
        subprocess.run(as_owner([tool("pg_ctl"), "-D", data, "-o", options, "-l",
                                 os.path.join(work, "log"), "-w", "start"]), **quiet)
        subprocess.run(as_owner([tool("psql"), "-h", work, "-p", port, "-U", "owner", "-d", "postgres",
                                 "-v", "ON_ERROR_STOP=1", "-q", "-c", "CREATE DATABASE example"]), **quiet)
        print(f"READY 127.0.0.1:{port}", flush=True)
        sys.stdin.read()
    finally:
        subprocess.run(as_owner([tool("pg_ctl"), "-D", data, "-m", "immediate", "stop"]),
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
