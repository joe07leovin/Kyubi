# First run straight from the installer
Status: BRIEF (owner's first real install, Windows 0.2.0 "everything", 2026-11-22; via reviewer)

Branch: main-work/first-run-install, from main. Never push to main.

## Why
After install, `/v1/first-run` answered 503 and the browser fell back to the token login; the
owner had to hunt for the one-time code.

## Cause (found)
The installer runs `kyubi first-run start` as the installing administrator; the first-run state
(`first-run.json`) is written owner-only (kyubi_fs::owner_only), so on Windows only that
administrator can read it. The service runs as `NT SERVICE\Kyubi`, cannot read it, and every
first-run call answers `unavailable` (503). The Linux and macOS installers hand the file to the
service account (chown); the Windows installer did not.

## Build
1. Windows installer: after `first-run start`, the state and the front door settings take the
   data and settings folders' own permissions (`icacls /reset`: administrators, system and the
   service account), then the service starts (it reads the front door settings at start).
2. The code on the Finish page (NSIS), printed by the Linux and macOS installers as today;
   "Open Kyubi" opens `http://127.0.0.1:9470/#/first-run` (places.toml); `first-run start`
   prints the same address.
3. Web: a box in first run never shows the token login. `/v1/first-run`: 200 → wizard, 410 →
   name and password sign-in, 404 (no wizard on this door) → token login, anything else or no
   answer → "Kyubi is starting", asked again until it answers.
4. Proof: Vitest; the Linux .deb check asserts `/v1/first-run` answers 200 `admin` right after
   install and the code is printed; Windows parts listed for the laptop.

## Don't
Touch kyubi-core or the contract crates; weaken the state file's privacy (it stays readable by
administrators, system and the service account only).
