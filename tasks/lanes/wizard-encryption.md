# Wizard encryption: first run turns encryption at rest on
Status: BUILT (reviewer 2026-11-21, encryption Result follow-up, decision 4)

Branch: main-work/wizard-encryption, from main-work/encryption. Never push to main.

## Why
Encryption at rest is built (tasks/lanes/encryption.md) but off without `encryption.toml`;
decision 4 left "the first-run wizard turning it on for new installs" as a follow-up. The
wizard's recovery key wraps the master key already, but nothing makes the key ring, so the
key on the set-up sheet opens nothing that holds data.

## Covers
- The recovery step makes the site's key ring through the key port (KeyProvider), once: a
  retried step or a second browser opens the same ring; each new recovery key the step issues
  is written into the ring's recovery copy, so the key on the sheet is always the one that
  restores the data.
- Finishing first run turns encryption on: `encryption.toml` (encrypt, rotate_days) is
  written when the site has none (an existing one is kept as it is), and the running process
  encrypts new records from then on without a restart.
- Existing plaintext logs stay readable (mixed logs read, as the encryption lane built).
Not here: re-writing old plaintext logs (`kyubi keys encrypt-copy` exists), TPM or cloud KMS.

## Build (one push each)
| Step | What |
| --- | --- |
| 1 | kyubi-security: a first-run hook (`AtRest`: keys issued, turn on) the wizard calls; keyring `refresh_recovery`. |
| 2 | kyubi-base at_rest: the hook (ring at the state store, settings beside the configuration) and a switchable process cipher installed at start (plain until turned on); role-screen wires it. |
| 3 | Tests (ring once, real key restores, plaintext still read, refusals), tutorial 036 update, Result, affected run. |

## What breaks (rule 14)
- The ring cannot be made (store unavailable): the recovery step is refused, nothing half made.
- Turning on fails: first run does not finish; asked again.
- Two browsers: one ring; the last issued key is the ring's recovery key.
- A record of another master key or a log encrypted elsewhere: refused as today.

## Don't
Touch kyubi-core or contract crates; overwrite a site's own `encryption.toml`; show a key the
ring does not hold.

## Check
`python3 tools/affected.py`; kyubi-security, kyubi-base, kyubi-role-screen, kyubi-front-door
tests; Vitest.

## Decisions taken as the safer option
| # | Decision |
| --- | --- |
| 1 | The ring is made at the recovery step, and each newly issued recovery key is written into the ring's recovery copy before it is shown; a ring that cannot be made or refreshed refuses the step (no key shown that would restore nothing). |
| 2 | Encryption turns on at finish (after "stored"), not at the recovery step: nothing is encrypted under a key the person has not confirmed keeping. |
| 3 | A site's own `encryption.toml` is never overwritten (even `encrypt = false`). |
| 4 | The process cipher is installed at every start as a switchable wrapper (one read lock per record); plain until turned on, so the in-process hand-over after first run encrypts without a restart. Without a ring, an encrypted record is refused with what to do. |
| 5 | The hook lives in kyubi-security (`first_run::AtRest`); paths and settings stay in kyubi-base (`at_rest::Wizard`); the web wizard is unchanged (it already shows the key the engine returns). |

## Result

| Step | Commit | What |
| --- | --- | --- |
| brief | 7120e400 | lane brief |
| 1 | cc17ee03 | `first_run::AtRest` hook (keys issued, turn on); `KeyRing::refresh_recovery` |
| 2 | 9d468994 | `at_rest::Wizard`, switchable process cipher; role-screen wires it |
| 3 | (this) | tests, tutorial 036 "Turn it on", Result |

| Test | Proves |
| --- | --- |
| `the_wizard_makes_one_ring_shows_its_real_key_and_turns_encryption_on` | one ring across two issues; the earlier key opens nothing, the shown key restores the ring elsewhere; not stored: nothing turned on; finished: `encrypt = true`, new records encrypted, the old plaintext log reads with the new ones |
| `a_site_with_its_own_settings_keeps_them_and_a_failed_ring_shows_no_key` | own settings kept; a ring this master key cannot open refuses the step |
| kyubi-security, kyubi-role-screen, kyubi-front-door suites | pass (first run unchanged for the browser) |

| Affected run (head c5010d3e, 1597 s) | Result |
|---|---|
| scope | 611 files, 88 crates (base is origin/main) |
| fmt, clippy, architecture | ok |
| tests | `collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (expected storage refusal); `shared_layers_have_no_adapter_knowledge`: two adapter names inherited from main's screens API (fake_plant.rs, writes/tests.rs), fixed here as on main-work/templates |
| web | Cypress binary not downloadable here |
