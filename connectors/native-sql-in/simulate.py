"""A throwaway, real PostgreSQL for the SQL source's tests: never a production server.

Starts PostgreSQL from the installed binaries in a temporary folder on the given port, loads a
small plant (sites, areas, lines, machines, readings, joined by foreign keys) and a Kepware
DataLogger narrow table, makes a read-only login, prints READY host:port and runs until stdin
closes. Every write the tests need goes through `write <sql>` lines on stdin, as the owner.
"""
import glob
import os
import shutil
import subprocess
import sys
import tempfile
import time

PLANT = """
CREATE TABLE sites (id integer PRIMARY KEY, name text NOT NULL);
CREATE TABLE areas (id integer PRIMARY KEY, name text NOT NULL, site_id integer REFERENCES sites(id));
CREATE TABLE lines (id integer PRIMARY KEY, name text NOT NULL, area_id integer REFERENCES areas(id));
CREATE TABLE machines (id integer PRIMARY KEY, name text NOT NULL, line_id integer REFERENCES lines(id));
CREATE TABLE readings (
  id bigserial PRIMARY KEY,
  machine_id integer NOT NULL REFERENCES machines(id),
  taken_at timestamptz NOT NULL,
  temperature numeric(6,2),
  speed double precision,
  quality integer
);
CREATE TABLE secrets (id integer PRIMARY KEY, word text);
INSERT INTO sites VALUES (1, 'Plant North');
INSERT INTO areas VALUES (1, 'Packing', 1), (2, 'Mixing', 1);
INSERT INTO lines VALUES (1, 'Line 1', 1), (2, 'Line 2', 2);
INSERT INTO machines VALUES (1, 'Filler', 1), (2, 'Capper', 1), (3, 'Mixer', 2);
INSERT INTO secrets VALUES (1, 'kept');
INSERT INTO readings (machine_id, taken_at, temperature, speed, quality)
  SELECT 1 + (n % 3), timestamptz '2026-11-21 10:00:00+00' + n * interval '1 second',
         20 + n % 7, 100.5 + n, 192
  FROM generate_series(1, 30) AS n;
CREATE TABLE datalog ("_NAME" text, "_NUMERICID" integer, "_VALUE" text,
  "_TIMESTAMP" timestamp, "_QUALITY" integer);
INSERT INTO datalog VALUES
  ('Line1.Filler.Temp', 1, '21.5', '2026-11-21 10:00:00', 192),
  ('Line1.Filler.State', 2, 'running', '2026-11-21 10:00:00', 192),
  ('Line1.Filler.Temp', 1, '21.75', '2026-11-21 10:00:01', 192);
-- A table that does not grow, for the smoke's replay check (the same batch twice); its rows
-- come after anything the live feed wrote, so a replay starting from a live position reads them.
CREATE TABLE datalog_fixed AS
  SELECT 'Line1.Filler.Temp'::text AS "_NAME", 1 AS "_NUMERICID", (20 + n % 10)::text AS "_VALUE",
         (timestamp '2099-01-01 00:00:00' + n * interval '1 millisecond') AS "_TIMESTAMP", 192 AS "_QUALITY"
  FROM generate_series(1, 3000) AS n;
-- The smoke's feed: rows keep arriving, as from a running data logger.
CREATE PROCEDURE feed() LANGUAGE plpgsql AS $$
DECLARE n bigint := 0;
BEGIN
  LOOP
    INSERT INTO datalog
      SELECT CASE WHEN i % 2 = 0 THEN 'Line1.Filler.Temp' ELSE 'Line1.Filler.State' END,
             1 + i % 2, (20 + (n + i) % 10)::text, clock_timestamp()::timestamp, 192
      FROM generate_series(1, 20) AS i;
    n := n + 20;
    COMMIT;
    PERFORM pg_sleep(0.01);
  END LOOP;
END $$;
CREATE ROLE reader LOGIN PASSWORD 'reader-pass';
GRANT SELECT ON ALL TABLES IN SCHEMA public TO reader;
"""


def binaries():
    found = shutil.which("initdb")
    if found:
        return os.path.dirname(found)
    patterns = ["/usr/lib/postgresql/*/bin", "C:/Program Files/PostgreSQL/*/bin",
                "/opt/homebrew/opt/postgresql*/bin", "/usr/local/opt/postgresql*/bin"]
    for pattern in patterns:
        for folder in sorted(glob.glob(pattern), reverse=True):
            if os.path.exists(os.path.join(folder, "initdb")) or os.path.exists(os.path.join(folder, "initdb.exe")):
                return folder
    sys.exit("FAIL: PostgreSQL is not installed (no initdb); install PostgreSQL 12 or newer")


def as_owner(argv):
    """PostgreSQL refuses to run as root; on such a box, run as the postgres user."""
    if hasattr(os, "geteuid") and os.geteuid() == 0:
        return ["runuser", "-u", "postgres", "--"] + argv
    return argv


def watch(bin_dir, data, work):
    """Stop the server once the fixture is gone, however it ended (its pipe closes)."""
    sys.stdin.read()
    stop(bin_dir, data, work)


def stop(bin_dir, data, work):
    subprocess.run(as_owner([os.path.join(bin_dir, "pg_ctl"), "-D", data, "-m", "immediate", "stop"]),
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    shutil.rmtree(work, ignore_errors=True)


def main():
    if sys.argv[1] == "--watch":
        return watch(*sys.argv[2:5])
    port = sys.argv[1]
    if port == "0":
        import socket
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = str(probe.getsockname()[1])
    bin_dir = binaries()
    work = tempfile.mkdtemp(prefix="kyubi-sql-pg-")
    if hasattr(os, "geteuid") and os.geteuid() == 0:
        shutil.chown(work, "postgres")
    data = os.path.join(work, "data")
    tool = lambda name: os.path.join(bin_dir, name)
    quiet = dict(stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    # Logins over TCP need their password; the fixture's own writes use the local socket.
    secret = os.path.join(work, "owner-pass")
    with open(secret, "w") as f:
        f.write("owner-pass\n")
    if hasattr(os, "geteuid") and os.geteuid() == 0:
        shutil.chown(secret, "postgres")
    subprocess.run(as_owner([tool("initdb"), "-D", data, "-U", "owner", "--pwfile", secret,
                             "--auth-local=trust", "--auth-host=scram-sha-256"]), **quiet)
    options = f"-p {port} -c listen_addresses=127.0.0.1 -k {work}"
    subprocess.run(as_owner([tool("pg_ctl"), "-D", data, "-o", options, "-l",
                             os.path.join(work, "log"), "-w", "start"]), **quiet)
    watchdog = subprocess.Popen([sys.executable, os.path.abspath(__file__), "--watch", bin_dir, data, work],
                                stdin=subprocess.PIPE)
    psql = lambda database: as_owner([tool("psql"), "-h", work, "-p", port, "-U", "owner",
                                      "-d", database, "-v", "ON_ERROR_STOP=1", "-q"])
    try:
        subprocess.run(psql("postgres") + ["-c", "CREATE DATABASE plant"], **quiet)
        plant = psql("plant")
        subprocess.run(plant, input=PLANT.encode(), **quiet)
        feeding = None
        if "--feed" in sys.argv:
            feeding = subprocess.Popen(plant + ["-c", "CALL feed()"], stdout=subprocess.DEVNULL,
                                       stderr=subprocess.DEVNULL)
        print(f"READY 127.0.0.1:{port}", flush=True)
        # The shared smoke owns this process and kills it when done; tests drive it by stdin.
        while feeding:
            time.sleep(3600)
        for line in sys.stdin:
            if line.startswith("write "):
                started = time.monotonic()
                subprocess.run(plant + ["-c", line[6:]], **quiet)
                print(f"DONE {time.monotonic() - started:.3f}", flush=True)
        if feeding:
            feeding.kill()
    finally:
        stop(bin_dir, data, work)
        watchdog.stdin.close()


if __name__ == "__main__":
    main()
