# The real-engine walk

One walk from a fresh box to readings, on the real engine, nothing stubbed: first run (code from
the file the engine writes, admin, recovery key), a site (name, ISA-95), a source (MQTT and
Sparkplug B on a local TLS broker with a user and password, its CA uploaded), Choose points from
the set-up draft, Test (a reading), Tag names, an output (MQTT JSON to the same broker), Check and
sign, and readings in Site › In. Test data only: EXAMPLE names, a self-signed CA made per run.

Needs: Node, mosquitto, mosquitto_passwd and mosquitto_pub, and openssl (on PATH or
KYUBI_E2E_MOSQUITTO, KYUBI_E2E_MOSQUITTO_PASSWD, KYUBI_E2E_MOSQUITTO_PUB, KYUBI_E2E_OPENSSL). The
front door's port (9470) must be free. Windows and Linux.

```sh
python tools/e2e-real/program.py <new folder>          # web build, kyubi, the two adapter packages
KYUBI_E2E_PROGRAM=<folder> npm --prefix web run e2e:real            # Cypress: both *.real.cy.ts specs
KYUBI_E2E_PROGRAM=<folder> npm --prefix web run e2e:real:playwright # the same walk, Playwright
```

Each step is printed (`[e2e-real] hh:mm:ss i/14 …`, one per step of walk.json); a failure prints the engine's last log lines.
The steps are data (web/cypress/real/walk.json), played by Cypress (web/cypress/real/play.ts) and
Playwright (playwright.mjs) alike. A run takes about 75 s.
