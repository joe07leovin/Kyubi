# Encryption at rest
Status: BUILT, waiting for review (on core-split; the reviewer measures a Pi) (owner 2026-11-20 "everything should be encrypted"; docs/designs/install-devops.md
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
| Piece | Where | Commit |
| --- | --- | --- |
| Key ring: data keys wrapped by the master key; rotation; recovery copy | kyubi-security keyring.rs; key port wrap / unwrap / recovery_copy / restore | d8a73b0b |
| `Encrypted` record (kind 36, every log via the table's `any`); encrypt, then seal | keyring.rs; core `Record::to_bytes` / `from_bytes` | 17005466 |
| WAL: writer encrypts after the inner log rule; readers open after verifying; sealed() and Import keep ciphertext | kyubi-wal config / writer / reader / read | 73be9295 |
| Wiring: `encryption.toml`, the ring beside the state store, installed at start; an opened envelope writes its sealed bytes | kyubi-base at_rest.rs, main; core `Envelope::opened` | 6fa63ab5 |
| `kyubi keys` status / rotate / restore / encrypt-copy | at_rest.rs, cli.rs | c1c772c3 |
| Overhead measured; tutorial 036 | at_rest_tests.rs | 3cf770a2 |
| Files at rest: status cache (read side), set-up draft, parquet exports (chunked); `kyubi keys open-file`; the rules log sealed | at_rest.rs, operations.rs, front_door_setup.rs, parquet_export.rs, kyubi-wal config | b3878121 |

Measured (release, this cloud box, AES-256-GCM, 20 000 small records, two runs each):

| Run | Append | Read back |
| --- | ---: | ---: |
| plain | 42 / 36 ms | 38 / 25 ms |
| encrypted | 59 / 54 ms | 36 / 33 ms |

That is about 1 µs extra per record: 28 % of the log's own top speed (500 000 records/s),
about 1 % of one core at 10 000 readings/s. The Pi (ChaCha20) is the reviewer's to measure.

| What breaks | Test |
| --- | --- |
| Wrong or missing key, another master key: refused, says what to do | keyring changed_bytes…; at_rest a_computer_without_the_key…, keys_rotate_and_restore… |
| Changed ciphertext, nonce, algorithm, log (AAD) | keyring changed_bytes…, records_encrypt_then_seal… |
| Lost master key without recovery: plain message, nothing read | at_rest a_site_encrypts… (no master), keys_rotate_and_restore… |
| Nonce reuse | random 96-bit per record; rotation (`rotate_days`) bounds records per key |
| Mixed plaintext and encrypted records in one log | at_rest a_log_is_encrypted_then_sealed… |
| An opened record never written onward in clear | at_rest an_opened_envelope_writes_its_sealed_bytes… |
| A file at rest opened for another purpose, or changed | at_rest a_file_at_rest_opens_only_for_its_purpose… |
| An export cut, with chunks swapped, or extended | at_rest an_export_is_encrypted_in_chunks… |
| The rules log encrypted by mistake | at_rest the_rules_log_stays_sealed… |

Proof (rule 16): `python3 tools/affected.py --base origin/main-work/core-split` at f0e24455,
88 crates (debug info off, USER and the Python fixtures set): fmt, clippy, architecture ok;
398 `test result: ok`.

| Failure in the run | Verdict |
| --- | --- |
| kyubi-base `run_kokonoe::…acked` | known Windows-only test (fakes NTFS) |
| kyubi-core `adapter_agnostic` | fails on origin/main-work/core-split too; the core split's to fix |

| # | Decision |
| --- | --- |
| 1 | ring (already in the build) for AES-256-GCM and ChaCha20-Poly1305; no new crypto crate. |
| 2 | The `Encrypted` kind is owned by kyubi-security; the core only gained generic hooks (to/from bytes, opened envelope, `belongs`, the table's `any`), under its size cap. |
| 3 | One process-wide cipher, installed at start; configs built `sealed()` and Import logs (copies, replicas) keep ciphertext. |
| 4 | Encryption is off without `encryption.toml` (existing sites unchanged); the first-run wizard turning it on for new installs is a follow-up. |
| 5 | The rules log is always built sealed (kyubi-wal), so the rules runtime's deterministic tail check holds when it merges; encrypting it waits for the engine to encrypt within its own chain. |
| 6 | Read sides are rebuilt in memory from the (encrypted) logs; the ones kept on disk (the status cache) and the drafts (the set-up draft) are sealed whole; exports in chunks as written, so no plaintext touches disk. A person reads an export with `kyubi keys open-file`. |
| 7 | Still plain: the stored mapping bundle and naming evidence (many readers; next), and settings files (configuration a person edits). |
