# Installer start: the service running, a box already set up, a test box reset
Status: BUILT (owner's install test 0.2.0, 2026-11-22)

Branch: main-work/installer-start, from main. Never push to main.

## Why
The owner's Windows install: the service was left stopped (no code, no page); a reinstall over a
finished set-up showed nothing useful; resetting a test box by deleting C:\ProgramData\Kyubi is
refused (data\secrets belongs to the service's account).

## Cause found
The installer started the service only when `first-run prepare` succeeded, never checked
`sc start`, and waited only for a code file, which a finished box never writes.

## Fix
Browser roles always start the service (three tries, each exit code in the details), then
`kyubi first-run wait --seconds 60` asks GET /v1/first-run on this computer (200 open, 410
finished; no state or secret read). Finished: "Already set up: sign in with your name and
password", Open Kyubi goes to #/login (name and password). No answer: the page says Kyubi did
not start, with the log folder. Uninstall /DELETEDATA (or Yes): administrators take the folders
over by SID (icacls /setowner, takeown), then delete them; anything left is listed and said.

## Check
Linux: role-screen tests (wait reads 200/410/other/nothing), NSIS compiles -WX (both profiles),
web FirstRun tests (#/first-run and #/login on a finished box: name and password). Laptop:
windows_check.py (running right after install, wait = open; reinstall over finished: running,
410, no code; reset with /DELETEDATA: folders gone).

## Result
| Check | Result |
|---|---|
| Linux checks | clippy (workspace) clean; architecture 43; role-screen first_run 2 (wait 200/410/other/none); NSIS -WX both profiles (17 install tests); web 240 passed, 4 skipped, #/first-run and #/login on a finished box sign in by name and password |
| Finish page | the code read from first-run-code.txt (waited code_wait_seconds), large with Copy; silent: logs\install.log; none or unreadable: says so with the path |
| Known | role-screen speed test (twenty_thousand_points...) fails under this container's load, untouched here; Windows checks (windows_check.py) run on the laptop |
