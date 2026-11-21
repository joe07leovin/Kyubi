# Encryption at rest
Status: BRIEF (owner 2026-11-20 "everything should be encrypted"; docs/designs/install-devops.md
§3; tasks/known-holes.md; requested by the reviewer, 2026-11-21)

Branch: main-work/encryption, from origin/main-work/core-split (the log format is involved; the
core split lands first). Never push to main.

## Goal
What Kyubi keeps on disk is private, not only tamper-evident. Each record's body is encrypted
with a data key, then sealed. The chain verifies without any key (auditor, Nexo, the vault);
reading needs the key. A lost key without the recovery key is refused with a plain message.

## Today (facts)
| Piece | Where |
| --- | --- |
| Master key + recovery key (first-run wizard) | kyubi-security keys.rs `KeyProvider`, `StoreKeys` |
| Records sealed in plain bytes; chain over them | kyubi-core record/envelope, kyubi-wal writer |
| Only secrets protected (secret store) | kyubi-security |

## Build (one push each)
| Step | What |
| --- | --- |
| 1 | Key ring: data keys (AES-256-GCM, or ChaCha20-Poly1305 where the CPU has no AES), each wrapped by the master key; a ring file holds only wrapped keys; rotation makes a new data key, old ones stay wrapped. `KeyProvider` gains the master key for wrapping and opening by the recovery key. |
| 2 | Record format: an `Encrypted` kind (key id, algorithm, nonce, ciphertext of the inner record; log id as associated data). Encrypt, then seal: the envelope chains over the ciphertext. Known-answer bytes. |
| 3 | Log: the writer encrypts each record when the site has a key ring; the reader opens `Encrypted` records with the ring and gives the inner record; plaintext records (old logs) read as before; without the key a log still verifies, and reading says plainly which key is missing. |
| 4 | Wiring: `run` and every reader take the site's ring from the key port; settings say whether new records are encrypted (on for new installs). |
| 5 | Rotation (`kyubi keys rotate`, on a schedule from settings) and recovery on another machine with the recovery key; re-writing an old plaintext log as a sealed, verified encrypted copy. |
| 6 | Measured overhead (append and replay, with and without; laptop and a Pi by the reviewer), target well under 1 %. |
| 7 | Tutorial (rule 12), proof (rule 16). |

## What breaks (rule 14)
- A wrong or missing key: refused with which key is missing; never garbage.
- A changed ciphertext, nonce, key id or log id: refused (AEAD), and the chain shows the change.
- A lost master key without the recovery key: a plain message, nothing guessed.
- A nonce never repeats under one key (random 96-bit for AES-GCM within the key's record budget; rotation before the budget).
- Mixed plaintext and encrypted records in one log: both read.

## Not in this lane
Read sides, settings, drafts and exports at rest follow once the logs are encrypted (they are
rebuilt from the logs or written by the same port); TPM and cloud KMS providers plug into the
key port later (the shipped provider is the OS secret store).

## Result
(builder fills in)
