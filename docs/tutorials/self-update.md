# Updating Kyubi, and how it undoes a bad update by itself

## What it is
Kyubi installs a new version of itself the way a phone does, with one difference: a phone
that does not start after an update leaves you to fix it, whereas Kyubi tries the new version,
asks it whether it is healthy, and goes back to the version it had when the answer is no or does
not come in time. It installs only releases signed with a key you trust, it keeps the version
before for the way back, and it never touches the data folder (the sealed log stays as it is).

A release is a folder with three files: `release.json` (version, platform, the program's
SHA-256 and size), `release.sig` (the signature over it) and the program. The update source in
`update.toml` (beside the program) is a folder or an https address; with no network, a person
brings the release folder and runs `kyubi update apply --file`.

## Try it (Linux, a scratch folder; stand-in versions are tiny scripts)
Build Kyubi (`cargo build --locked -p kyubi-bin`), then in an empty folder:

```bash
mkdir program && cp <repository>/target/debug/kyubi program/kyubi
program/kyubi update new-key --private release.key
```
```
Private key: release.key (keep it off the plant network)
Public key for update.toml: <64 hex characters>
```

Trust that key, give a new version 10 s to prove itself, and (for this scratch folder only)
restart nothing, since no service runs here:
```bash
cp <repository>/crates/kyubi-host/update.toml program/update.toml
# In program/update.toml: keys = ["<the public key>"], health_seconds = 10,
# probe_every_seconds = 1, and under [restart]: linux = ["true"]
printf '[edge]\nid = "tutorial"\n' > kyubi.toml
```

A healthy stand-in version answers the health probe (`status --json`) as a running Kyubi does;
a bad one fails it:
```bash
cat > good.sh <<'EOF'
#!/bin/sh
if [ "$1" = status ]; then printf '{"phase":"running","at_ms":%s,"instance":7}' "$(date +%s%3N)"; exit 0; fi
echo "this is Kyubi 9.0.0"
EOF
printf '#!/bin/sh\nexit 1\n' > bad.sh
chmod +x good.sh bad.sh
```

| Run | What you see |
| --- | --- |
| `program/kyubi update sign --private release.key --program good.sh --version 9.0.0 --out release-9.0.0` | `Signed release 9.0.0 in release-9.0.0` |
| `program/kyubi update apply --file release-9.0.0 --config $PWD/kyubi.toml` | `Updated to 9.0.0: it answered healthy and stays.` |
| `program/kyubi update status` | `Active: 9.0.0` and `Previous: the installed version` |
| `program/kyubi update launch -- --version` (what the service manager runs) | `this is Kyubi 9.0.0` |
| `program/kyubi update sign --private release.key --program bad.sh --version 9.1.0 --out release-9.1.0`, then `program/kyubi update apply --file release-9.1.0 --config $PWD/kyubi.toml` | After about 10 s: `Alarm: 9.1.0 was not healthy (the probe ended with exit status: 1); switched back to 9.0.0.` (exit status 1) |
| `program/kyubi update status` | `Active: 9.0.0` and `Alarm: the update to 9.1.0 was rolled back: the probe ended with exit status: 1`; run it again and the alarm is gone (said once) |
| `ls program/versions` | `9.0.0` only: the version that failed is not kept |
| Sign `good.sh` as `8.0.0`, then `apply` it | `kyubi update: 8.0.0 is older than the running 9.0.0; ask for a downgrade to install it`, and nothing changes. `--allow-downgrade` asks for one. |

On a real box the `[restart]` line is the service manager's (`systemctl restart kyubi.service`,
or `Restart-Service` on Windows), the systemd unit and the Windows service start Kyubi through
`kyubi update launch`, and the probe asks the real run. In a container, `kyubi update check`
only says that a newer image exists; whatever runs the container pulls it (Kubernetes and Helm
roll themselves).

## When it goes wrong
- A release changed after signing: `the program file does not match the release: … bytes, the
  release says …` (or `its SHA-256 differs`); a release with no `release.sig`: `the release has
  no signature`; signed with a key not in `keys`: `the release's signature does not verify
  against a trusted key`. Nothing is staged.
- No key trusted (`keys = []`, as shipped): `no update key is trusted in the settings`. A box
  updates only once its owner has trusted a key.
- The machine loses power during an update: the next start runs the version that was running,
  or the new one once; started again before it was proven healthy, the version before it runs
  and the service log says `alarm: the update to … was rolled back: it stopped before it was
  proven healthy`.
- `kyubi update rollback` with nothing to go back to: `there is no previous version to go back to`.
