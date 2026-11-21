# Install wizard: native installers ask the box's role, one browser first-run wizard
Status: BRIEF (design owner-approved 2026-11-21: docs/designs/v27/install-wizard.html,
?v=win|mac|lin|web; requested by the reviewer on the owner's behalf, 2026-11-21)

Branch: main-work/install-wizard, from origin/main. Never push to main.
Prompt: `Read rules.md, docs/designs/v27/install-wizard.html, docs/designs/install-devops.md and
tasks/lanes/install-wizard.md on branch main-work/install-wizard, then build it.`

## Goal
Installing Kyubi asks one question on every system, the box's role, and then one browser wizard
that looks the same everywhere: the first admin, the recovery key, and the hand-over to the
existing set-up Form. A headless box proves the person in the browser is the installer with a
one-time code the installer printed.

## Covers / does not cover
Covers: the role question in the Windows installer (NSIS: welcome, role, install, finish with
"Open Kyubi"; silent `/S /ROLE=`), the Linux deb and rpm (a tty question, `KYUBI_ROLE` for none),
a new macOS form (Kyubi.pkg inside Kyubi.dmg, a launchd daemon as the third service form beside
the Windows service and systemd, macOS places, the role from the pkg choices); the first-run
wizard in the browser (first admin, recovery key, hand-over); the one-time code; a key-provider
port with one provider; uninstall keeping data on all three; a tutorial.
Does not cover: encryption at rest of the data itself (a later lane fills the key port's real
use); more people than the first admin (Settings); signing and notarising certificates (the CI
steps take them as secrets when present and say "unsigned" when not).

## Build on
The install profiles data (crates/kyubi-bin/profiles.toml: the role list and titles come from
it, never from installer code), packaging/places.toml (every place by form, with a new macos
form), the service host (crates/kyubi-bin/src/service*), the existing NSIS script and Linux
maintainer scripts, the credential store (kyubi-security::secret_store), the front door's
identities and limiter (kyubi-front-door), the web app (React + TS strict, NOMOS tokens, strings
in one file, Vitest and the Cypress design gate), the existing set-up Form.

## Build
0. (Reviewer, 2026-11-21) The service host and the self-updater move out of the composition root
   into their own crate, kyubi-host: a move, no logic change. One `ServiceManager` trait with one
   implementation per platform service manager (Windows service, systemd, launchd), chosen in
   kyubi-bin's main.rs. kyubi-host depends on no role and not on kyubi-base (the one helper it
   took from the base, the atomic file write, moves down to kyubi-fs, which the base now calls).
   An architecture test holds both: kyubi-host's closure has no base or role; kyubi-bin calls
   kyubi-host and holds no service or update code. launchd is then the third implementation.
1. Role at install. One program per platform carries the roles; the role chosen at install is
   written to the settings (`[install] profile = "<key of profiles.toml>"`) and only that
   profile's roles register at start, so a command of another role answers exactly as a build
   without it does ("not installed in this profile …"). The installers read the profile keys and
   titles from a file generated from profiles.toml at packaging time.
   - Windows: NSIS pages welcome, role (radio list from the data), install, finish with
     "Open Kyubi" (opens the first-run address); `/S /ROLE=<key>`; an unknown role is refused.
   - Linux: postinst asks on a tty (numbered list from the data, default edge-screen), reads
     `KYUBI_ROLE` when set, and with no tty and no variable takes the safe default (edge) and
     says so; an unknown value is refused before anything is changed.
   - macOS: a pkg (pkgbuild + productbuild) with one choice per profile, inside a dmg (hdiutil);
     a LaunchDaemon plist run by the same service host; places /Library/Application
     Support/Kyubi (data), /Library/Logs/Kyubi (logs), /Library/Kyubi (program), /etc-style
     settings under the data folder; `installer -pkg … -applyChoiceChangesXML` for IT.
2. First-run wizard (front door + web), the same on every system:
   - The installer creates a one-time code (8 digits, shown as 4821-7736) and prints it; only
     its hash is kept. It is required when the box was installed headless (Linux without a
     display, silent installs), and offered otherwise. Single use, rate limited (5 tries per
     10 minutes, then locked until a new code is made with `kyubi first-run code`), expires after
     24 hours.
   - (1) First admin: name and password (at least 12 characters), hashed with PBKDF2-HMAC-SHA256
     (ring, already a dependency, 600,000 rounds, random salt); the browser gets a token bound
     as the admin's identity in the front door.
   - (2) Recovery key: from a key-provider port (`KeyProvider`: create the master key, give the
     recovery key once, wrap the master key under it); the shipped provider generates the keys
     and keeps the wrapped master key in the credential store. Shown once in groups
     (K7QF-2M9X-…), print and save as file, "I have stored it" required before finishing.
   - (3) Hand-over: the existing set-up Form; leaving there is fine (next sign-in lands on "Set
     up your first site").
   - Once finished, every first-run route answers 410 and the wizard cannot run again.
3. Uninstall keeps the data folder on all three (Windows asks "also delete my data", default
   no; deb remove and rpm erase keep it, purge removes it; the macOS uninstall script keeps it).
4. Tutorial (rules 12): install on each system, finish in the browser, what goes wrong.

## What breaks (rules 14), each with its test
- The one-time code: wrong code counted and limited, a used code refused, an expired code
  refused, code compared in constant time, never logged.
- The wizard after it finished: every first-run route refused; a second admin cannot be made.
- Hostile input: oversized and control-character names, short passwords, JSON larger than the
  cap, a role not in the profiles data (all installers), a recovery step finished without the
  acknowledgement.
- Uninstall keeps data (each form's check script); upgrade keeps the role and the admin.
- Proof: macOS pkg built and checked in CI on a macOS runner (listed for the Mac mini); Windows
  installer steps listed for the laptop; Linux packages checked in the existing container
  check; `python tools/affected.py` (rules 16).

## Result
(builder fills in)
