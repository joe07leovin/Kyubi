# Release 0.3: adapters chosen in the installer; set-up screens to the frozen spec
Status: BUILT (owner-approved frozen spec, 2026-11-22)

Branch: main-work/release-0.3. Never push to main.

## Why
Owner decision for 0.3: adapters are chosen in the INSTALLER, not the web. The web first run is
Code › Admin › Recovery key › Done; Sources and Outputs show what is installed as a grid of cards
(v27); the Schema step is two tabs (Set up, Preview).

## Build
1. `kyubi adapters bundled [--set a,b] [--json]`: lists the shipped packages or makes the
   installed ones exactly a set (installs the missing ones through the same pinned install;
   unregisters the other bundled ones unless a connection or the settings name them). Entitlement
   seam: `kyubi_config::packages::Entitlement` with `AllFree` (0.3; the key comes later).
2. Windows: an Adapters page after Role (components page, grouped In / Out / Other, one line each,
   generated from connectors/*/card.toml and the build's catalogue; never hand-listed). Everything
   ticks all; other roles tick their cards' `suggested_for`. `/ADAPTERS=a,b` (card keys or package
   ids; unknown → exit 3 before any change). Modify: the installer is kept beside the program and
   Apps & features › Change runs it; the kept list preselects. Installed with `adapters bundled
   --set`, then the folder takes the data folder's permissions (the service account reads it).
   Key page: a slot (comment) only.
3. Linux and macOS: `KYUBI_ADAPTERS` (or the kept list, or the role's), refused before changes.
4. Web: no adapter step, no web install (first-run plugin routes, job, `/v1/packages/*` change
   port removed); Settings › Packages lists; empty Sources/Outputs say "Run the Kyubi installer
   again and pick Modify to add adapters"; no `kyubi …` command hint in any screen string (test).
5. Sources/Outputs: grid of cards (icon, title, one line, tags, Add), search and chips, up to three
   suggestions from data (template, then each card's `suggested_for`). Schema: Set up | Preview.
   One icon per protocol family in the cards.

## Decisions taken as the safer option
- Unticking an adapter in Modify only unregisters it (its stored object stays) and never one a
  connection or the settings name; the installer logs each line.
- Scan: no network scan exists without kyubi-core changes; no Scan button (never a dead one).
- Installer pages cannot be screenshotted here (no Windows, no wine): the laptop takes them.
- MQTT in carries Sparkplug B: suggested_for added to its card (data), so a plant box suggests
  OPC UA and MQTT in (two cards; no separate Sparkplug-in package exists).

## Result
| Step | Check |
|---|---|
| 1 | kyubi-config unregister/entitlement test; workspace clippy clean; architecture 43 |
| 2–3 | tools/tests/test_install_roles.py 23 passed (adapters page, defaults, /ADAPTERS, shell choice, hostile names); NSIS compiles -WX with and without adapters |
| 4 | front-door, engine-api, role-screen tests pass; web contract regenerated; FirstRun tests 18 |
| 5 | web tsc, lint, build, vitest pass; screenshots against the real bundled cards, light and dark, 1280x720 and 1366x768 |
| Windows | windows_check.py: /ROLE=everything lists every shipped adapter; /ADAPTERS, Modify, unknown refused (laptop) |
| Not here | Scan (BLOCKED, core); installer page screenshots (laptop) |

### Fixes from the real install (reviewer, 0.3.0 exe)

| Fix | Proof |
|---|---|
| One identity: each card's `[[packages]] id` is the manifest's; the packager refuses a mismatch; catalog.toml carries `id`; the installer, roles and /ADAPTERS use ids | test_package_adapters: every catalogue id = its adapter.toml id, "everything" = every shipped id |
| `adapters bundled --set`: unknown names reported with the valid ids, the rest installed, non-zero exit; installers exit non-zero (NSIS 5, Linux/macOS 1) and log it | test_package_adapters (one unknown among all) |
| Modify on a used box: `adapters bundled` needs no settings DB or keys (shipped package limits when the settings cannot be read; no key ring opened) | same test with an unreadable settings DB and key ring; Windows: laptop |
| Schema step: schemas as the adapter grid; ISA-5.1 out by its card `role = "naming"`; machine types folded with their line; plates on every step; tree lines by CSS; sample in an inset; topic and message carry the same site id | kyubi-schema-choices, role-screen, vitest (plates), Cypress gate (laptop) |
| Not done | Upload a company schema: the custom-schemas path stores naming templates, not structure packs; a structure-pack upload needs its own engine path |

### Linux walk (this container, d7b14559; no systemd, so the unit's ExecStart was run by hand as `kyubi`)
| Step | Outcome |
|---|---|
| Build | kyubi by `cargo zigbuild` for glibc 2.28; adapters by `cargo build` (rdkafka's zig build lacks curl headers here); `package_install.py linux` → .deb and .rpm |
| `KYUBI_ROLE=everything dpkg -i` | 26 adapters installed by id; no code printed (the postinst waits for it only under systemd) |
| Service by hand | code written to /var/lib/kyubi/first-run-code.txt (0600 kyubi): `One-time code: XXXX-XXXX` |
| First run over HTTP | admin 200; recovery 200 twice, same key; finish 200; GET /v1/first-run 410; login 200 |
| setup_choices | 25 of the catalog's 26: all but `native-clamav-scan` (a scan package, not a source or output) |
| Modify: `KYUBI_ADAPTERS=<all but native-webhook> dpkg -i` | `removed native-webhook`; setup_choices 24; again with it: `installed native-webhook`, 25 |
| Unknown id in KYUBI_ADAPTERS | refused before any change, valid ids listed, exit 1 (dpkg leaves it half-configured; `dpkg --configure kyubi` restores) |
| `dpkg --purge` | kept data, settings, logs (as before); says how to delete them |
| `KYUBI_DELETE_DATA=1 dpkg --purge` with the service running | FIXED: purge never deleted data; then a still-running process kept the account. Now it stops the account's processes and deletes data, settings, logs, program and the account; checked nothing is left; test `test_purge_deletes_the_data_only_when_asked` |

Stale screens (owner's install shipped a web/dist from 2026-11-21): a release build of the front
door now refuses a web/dist missing or older than web/src, index.html, the package files or the
Vite settings (`crates/kyubi-front-door/build/web_fresh.rs`; dev builds warn; KYUBI_WEB_NOT_EMBEDDED=1
only for a build with no screens). Every page names its commit (`<meta name="kyubi-build">`);
built.test.ts, linux_check, windows_check and package-release.ps1 refuse screens from another
commit. CI's macOS package job now builds the web first. Proven: touching web/src/main.tsx fails
`cargo check --release -p kyubi-front-door`; after `npm run build` it passes.

Tags and Rules (owner review): a position card shows the first `card_values` (screens.toml, 12)
values, then "Show all M" with a search inside the card. The engine refuses a rule whose sentence
names a red tag (Ask start and keep, and approving a version; the plain reason is the draft's
problem). A version approved with amber names (valid, not in the model yet) is held by Kyubi as
"waiting for PT-205" (a sealed RuleRunState by kyubi, so it never evaluates) and starts on its own
once the model has them (checked every `rule_wait_check_ms`, the start sealed too); a person's
pause is never touched. The new-rule box opens empty, only from New rule. Tests: role-screen
the_engine_refuses_red_names_and_holds…, the ask refusal test; role-rules kyubi_holds_a_rule…;
web Tags and Rules tests.
