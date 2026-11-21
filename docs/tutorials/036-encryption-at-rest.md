# Keep the site's data encrypted at rest

Kyubi's logs are tamper-evident: each record is chained to the one before. With encryption
at rest they are private too:
- each record is encrypted with a data key, then sealed;
- anyone can still check the chain without the key (an auditor, Nexo, the vault);
- reading the records needs the key.

## Turn it on

On a new box the first-run wizard turns it on for you:

1. **2 of 3 · Save your recovery key.** Showing the key makes the site's master key and its key
   ring (`keyring.json` in the state folder). Asking again (a reload, a second browser) gives a
   new key and the ring keeps only the newest one's copy: the key on your sheet is the one that
   restores the data, the earlier one opens nothing.
2. Tick **I have stored it** and **Next**: Kyubi writes `encryption.toml` (`encrypt = true`,
   `rotate_days = 90`) and encrypts new records from that moment, without a restart. A site that
   already has its own `encryption.toml` keeps it as it is.

Logs written before stay plaintext and read as before (`kyubi keys encrypt-copy` makes an
encrypted copy of one). If the key ring cannot be made, the recovery step says the set-up state
is not available and shows no key; ask again once the state folder can be written.

On a box set up without the wizard, keep the recovery key with the set-up sheet and put
`encryption.toml` beside the configuration:

```toml
encrypt = true      # encrypt new records
rotate_days = 90    # a new data key every 90 days (0: only by hand)
```

The next start makes the key ring in the state folder (`keyring.json`). The ring holds the data
keys, each wrapped by the master key, never in clear. It also holds a copy of the master key
wrapped by the recovery key.

- New records are encrypted from then on.
- Older records stay as they were and read as before.
- Each record is encrypted with AES-256-GCM, or ChaCha20-Poly1305 on a CPU without AES
  instructions (a Raspberry Pi).

```powershell
kyubi keys status
```

```text
New records encrypted: yes
Current data key: 1 (Aes256Gcm), in use since 1795000000000 ms
```

## Rotate

```powershell
kyubi keys rotate
```

New records use the new data key; older keys stay in the ring for older records. With
`rotate_days`, Kyubi rotates by itself at start when the current key is older.

## Encrypt an old log

A log written before encryption can be copied into a new folder, each record encrypted and
sealed in a new chain, which is then read back and checked:

```powershell
kyubi keys encrypt-copy data\raw data\raw-encrypted
```

## Exports, drafts and caches

When the site encrypts, these are encrypted with the same keys:
- Parquet exports are encrypted in chunks as they are written.
- The set-up draft and the status cache are encrypted whole.

To give a person or a tool a readable copy:

```powershell
kyubi keys open-file exports\site-a.parquet C:\temp\site-a.parquet
```

A cut or changed file does not open.

## Open the data on another computer

Copy the state folder (with `keyring.json`) and the logs to the new computer, then:

```powershell
kyubi keys restore K7QF-2M9X-VR4D-8HTL-PW3C
```

Without the recovery key nothing opens. Every command says so plainly ("this site's data is
encrypted and this computer cannot open its keys; restore them with `kyubi keys restore` and the
recovery key from the set-up sheet") and reads nothing. A wrong recovery key, or a computer
that already holds another site's keys, is refused.

## What it costs

Measured on the build machine (AES-256-GCM): about 1 µs per record, appending and reading back.
At 10,000 readings a second that is about 1 % of one CPU core:

```powershell
cargo test --release -p kyubi-base at_rest_overhead -- --ignored --nocapture
```

## Check it

```powershell
cargo test --locked -p kyubi-security keyring
cargo test --locked -p kyubi-base at_rest
```
