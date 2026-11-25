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
