# Wizard encryption: first run turns encryption at rest on
Status: BRIEF (reviewer 2026-11-21, encryption Result follow-up, decision 4)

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

## Result
