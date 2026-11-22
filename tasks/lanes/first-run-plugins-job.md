# First run: installing the chosen connectors as a job
Status: BUILT

Branch: main-work/first-run-plugins-job, from main. Never push to main.

## Why
Reviewer walk-through of the 0.3.0 Windows installer: `POST /v1/first-run/plugins` with five
packages (kyubi-mqtt-sparkplug, kyubi-opcua-native, native-timescaledb, native-postgres,
native-http-json) closed the connection with no HTTP response (curl 000); only native-http-json
was installed and nothing was logged.

## Cause (found)
The install ran inside the request. The front door ends every connection after
`connection_timeout_ms` (5 s, config/front-door.toml) with no response and only a transport
access record. The request read and pin-checked the whole bundled catalogue three times (the
size check's `offer`, the installer's `offer`, then `bundled`), then installed every package,
each one checked again. On Windows, with 25 program-file packages, that is longer than 5 s.
The blocking work went on after the connection was dropped, and a failure was returned as a
plain 400 with no reason, so nobody saw it. Also, a refused id stopped the whole install.

## Fix
- `POST /v1/first-run/plugins` answers 202 at once with a job: one result per chosen package
  (`waiting` until it is reached). The install runs on a thread of its own.
- `GET /v1/first-run/plugins/job`: the job; each package is `installed`, `already_installed`,
  `refused` or `failed`, the last two with their reason.
- One package at a time (kyubi-config `install_bundled_each`: the catalogue is admitted once,
  each package then installed through the same pins, review and registry); one that fails does
  not stop the others.
- Every refusal and failure is logged with its reason (front door and program side); a package
  never reached, even after a panic in the installer, is recorded as failed with why.
- Asked again while a job runs: the same job, nothing more started. `finish` answers 409
  `installing` until the job is done. A package named twice is refused (400).
- The size check no longer reads the catalogue in the request: at most `page_items` ids.
- Wizard step 3 follows the job and shows each connector's result; if one is not installed it
  stays on the page with the reasons and a Go on button.

## Decisions taken as the safer option
- A second POST during a job returns that job rather than starting another.
- The end of the first run waits for the install (409) rather than leaving it half done.
- The wizard does not end by itself when a connector was not installed.

## Check
fmt; clippy (workspace, all targets, all features); architecture; kyubi-front-door,
kyubi-role-screen, kyubi-config tests; web tsc, lint, vitest. Windows: the reviewer's walk-through.

## Result

| Check | Result |
|---|---|
| kyubi-front-door | 39 passed: job answered at once (202), same job on a second POST, finish 409 while installing, one failure with its reason and the four others installed, an installer that panics still ends its job |
| kyubi-role-screen plugins | five bundled program-file packages plus one not shipped: one result each, five installed, the other refused with its reason; already installed not again |
| kyubi-role-screen (all) | 64 passed; the speed test `twenty_thousand_points…` failed once under load, passed alone |
| kyubi-config, architecture (36), clippy workspace | ok |
| web | tsc, lint ok; vitest 219 passed, 4 skipped (built.test.ts passes after a build) |
| Not covered here | the Windows walk-through itself (laptop); a log-capture test (failures are logged with `tracing::warn!`, checked by reading) |
