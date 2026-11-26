# PostgreSQL 14 through 18 for native-postgres
Branch: main-work/postgres-versions, from main. Never push to main.

## Why
`connectors/native-postgres/versions.toml` spoke 16 only; real sites run 14-18. A set-up Test
of the output passed against a 17 server while the running output refused it ("announced 17.2;
package accepts from 16"): the Test never asked the server its version.

## Build
1. versions.toml speaks 14-18.99; one level, because every statement in sql.toml and the
   extended-query protocol are the same across these majors (a major that differs gets its own
   level in data, never a number in code). Simulator conformance per announced major.
2. Conformance against a real server of each major that can be run here, started by the test
   on a temporary port with EXAMPLE data; a recorded reason for each major that cannot.
3. The output's Test reads the server version and applies the same rule the running output
   uses (versions.toml), and says so in plain words.

## Result

| Part | Commit | Check |
|---|---|---|
| 1 versions 14-18, one level | 18db6859 | native-postgres conformance 13/13 (simulator announcing 14.13, 15.8, 16.4, 17.2, 18.0 open; 13.16 and 19.0 refused, no rows) |
| 2 real servers per major | 03a4b626 | `tests/majors.rs` (ignored; run with `--ignored`): 16.15 installed; 14.25, 15.20, 17.12, 18.7 from `postgres:<major>` images via podman. Each opened, 3 sealed records stored and read back. pgdg apt is refused by this network (403), hence images |
| 3 Test checks the version | this commit | `Host::check`: opens as the running output does, applies versions.toml, closes; nothing delivered. `connections test` says "connected; PostgreSQL server 17.2 accepted". Conformance: 17.2 accepted, 13.16 refused with both numbers, no rows. kyubi-bin destination test, role-screen 97, architecture 57, clippy clean |

Decision (safer for the person): the Test now opens the destination, so an SQL output's Test
creates its tables if missing (the same statements the running output runs on its first open);
it delivers no record and moves no position. A version the package refuses is refused before
any table is touched.
