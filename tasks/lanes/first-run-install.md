# First run straight from the installer
Status: BUILT (owner's first real install, Windows 0.2.0 "everything", 2026-11-22; via reviewer)

Branch: main-work/first-run-install, from main. Never push to main.

## Why
After install, `/v1/first-run` answered 503 and the browser fell back to the token login; the
owner had to hunt for the one-time code.

## Cause (found)
1. The installer ran `kyubi first-run start` as the installing administrator; the first-run
   state (`first-run.json`) is written owner-only, so the service (`NT SERVICE\Kyubi`; on Linux
   and macOS the service user, when a chown was missed) could not read it, and every first-run
   call answered `unavailable` (503); the browser then fell back to the token login.
2. The release archive carried kyubi, adapters/ and deploy/ only: no context/ (schema packs,
   dictionary, naming, units, patterns, templates) and no Ask provider files, and a new box
   names no `[context]` folder, so the set-up Form offered no schema.

## Build
1. The service makes the first-run state and the one-time code itself, when it starts with the
   wizard on and no admin, under its own account in its own state folder, and leaves the code in
   `first-run-code.txt` (the folder's permissions; 0600 on Unix). The installers run
   `kyubi first-run prepare` (front door settings only), start the service, wait for the file
   and show it (NSIS Finish page, postinst/postinstall output). `kyubi first-run start` prints the
   waiting code, or makes one and hands the files back to the folder's owner.
2. The code is taken with or without its dash and spaces (normalised, constant-time compare,
   tries and lock unchanged); the field is visible text, `autocomplete=one-time-code`.
3. Web: a box in first run never shows the token login (200 wizard, 410 sign-in, 404/501 token
   login, anything else or no answer: "Kyubi is starting", asked again).
4. Data folders: `packaging/data-folders.toml` names every folder read at run time;
   `tools/data_folders.py` copies them into the archive all forms are made from; one lookup
   (beside the program, else the repository's); no `[context]` folder means the shipped packs;
   the Schema step cannot be passed without a pack and says why; `kyubi first-run schemas`.

## Don't
Touch kyubi-core or the contract crates; weaken the state file's privacy (it stays readable by
administrators, system and the service account only).

## Result

| Step | Commit | What |
|---|---|---|
| brief | 139d0fd7 | cause and plan |
| 1-3 | 02e44196 | service makes the code; installers prepare, start, wait, show; dash-free code; "Kyubi is starting"; /#/first-run |
| 4 | 5cfd9390 | data folders shipped from one list; shipped schema packs offered; Schema step blocks with its reason |
| 5 | branch head | first run step 3 "Choose what to connect": bundled packages as cards (icon, tags, one line, `suggested_for` profiles, all in each `connectors/*/card.toml`), search and kind filter, only ticked ones installed (`/v1/first-run/plugins`, admin only, before the end, 410 after); first run ends after it; Settings lists installed packages |

| Check | Result |
|---|---|
| Linux, service as its own account (kyubisvc), prepare as root | before: root-owned state, 503 `unavailable`; after: service-made state and code file 0600 kyubisvc, `/v1/first-run` 200 `step admin`, `first-run start` prints the same code |
| first_run_cli (real program) | prepare only, `kyubi run` makes the code, 200 admin, code typed without its dash makes the admin |
| kyubi-security | 12 first-run tests: with/without dash and spaces, wrong typed code counts, lock unchanged, code waiting |
| Release shape away from the repository | `first-run schemas` lists isa51, isa88, isa95, isa95-isa88 from `program/context/schema` (also through a link) |
| test_data_folders, test_install_roles | 21 passed; NSIS compiles with warnings as errors (both profiles) |
| Vitest | auth, app, setup: 77 passed |
| Step 5 unit/security | kyubi-config: only chosen installed, unknown id installs nothing; kyubi-role-screen: 3 plugins tests (role ticks, unsafe card refused, every shipped card names real profiles); kyubi-front-door: admin only, >offered/not-a-list/unknown refused, 410 after finish; Vitest auth/app/components 83, settings/setup 21 passed |
| affected.py (head 7cd26a62 + Ask set-up merged, 90 crates, 1596 s) | fmt, clippy ok; architecture: Ask set-up's hex helper and the simulator's UPLOAD_BYTES flagged, fixed in the next commit (architecture 36 passed, Ask 11 passed); tests: only `collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (expected storage refusal); web: Cypress (below) |
| web Cypress | review-layout.cy.ts:120 and check_web.py still name kyubi-ui-v26.html, deleted on main in a175335a (not this lane) |

Windows, for the laptop (cannot run here):
- `python packaging/tests/windows_check.py --installer Kyubi-Setup-everything-<v>.exe --role everything`:
  the role step asserts the code file and its `One-time code`, `/v1/first-run` 200 step admin,
  no Everyone/Users on the code file, a wrong code 401.
- Interactive install: the Finish page shows the code; Open Kyubi lands on `/#/first-run`.
- `tools/package-release.ps1`: the new schema check (`kyubi first-run schemas` offers isa95).
- Upgrade over 0.2.0: the old admin-owned `first-run.json` is reset to the folder's permissions.
