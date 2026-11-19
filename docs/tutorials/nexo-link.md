# Two plants, one verified view

Nexo is a second copy of each plant's sealed notebook: it checks every page's seal before
confirming receipt. The plant keeps its own notebook and calls out; Nexo cannot command it.

## Try it

Use a clean checkout, Python 3.11+, OpenSSL on PATH, the pinned Rust toolchain, and a local
filesystem accepted by the log. From the repository root, in PowerShell or a shell:

```text
python tools/build_setup.py -- cargo build --locked -p kyubi-bin -p sealed-link -p template-source -p kyubi-nexo --bins --examples
python connectors/sealed-link/rehearse.py --kills 10
```

The rehearsal creates its own disposable directory, CA and private keys, starts the same
`kyubi nexo --settings …/central.toml` binary, installs two simulated plant sources and the
link package, and uses a human token to invite and approve each box. Expect:

```text
Enrolled box-one as plant-one from record 1; pending human approval
Approved box-one; decision records site-owner and time
Enrolled box-two as plant-two from record 1; pending human approval
Approved box-two; decision records site-owner and time
Both sites: plant-one, plant-two
Killed box-one and its installed link (cycle 1)
Resumed both sites after central and plant hard kills
...
PASS: two sites, verified copies, repeated central/plant kills and resumed delivery
```

Each cycle hard-kills a plant (including its link) and Nexo while the other plant keeps
collecting, then restarts them from disk. The final check reads the central copies through
the ordinary verified log reader and compares delivered sequences. Failure retains the
printed disposable evidence directory; success removes only that directory.

For the normal shared destination smoke and stress runs:

```text
python tools/build_setup.py -- python tools/smoke/run.py --case sealed-link --build-only
python tools/build_setup.py -- python tools/smoke/run.py --case sealed-link --no-build
python tools/build_setup.py -- python tools/stress/run.py --case sealed-link-store-forward --length short --no-build
```

The stress runner also needs the prerequisites declared in `tools/stress/requirements.txt`
and its Toxiproxy settings. All addresses, limits, waits and fixture kill counts are TOML data.

## Use your own boxes

Start from `config/nexo.toml`: supply public CA/server paths, the reviewed CA fingerprint,
private-key environment references and a human token reference. Serve HTTPS on 443. While
a box is stopped, invite its site with a human-authenticated `POST /v1/link/admin`
(`operation: invite`); submit its one-time code, original `box/raw` log, next sequence as
`valid_from`, and PKCS#10 DER bytes to `POST /v1/link` (`operation: enrol`). Capture the
returned site through `kyubi workspace settings` (owner `kyubi-site`) before restarting the box. Earlier records keep the box's
own site and original bytes. A person approves the exact returned CSR digest through the
admin route; `operation: certificate` returns only the approved public certificate.
Configure the installed link with that certificate and fingerprint, trusted CA and fingerprint,
endpoint, site and private-key reference. No data is accepted before approval.

Human-authenticated `POST /v1/look` with
`{"operation":"sites","after":null,"limit":100}` returns `items` and `next`. Each item has
the original log, site, durable sequence/hash, last contact, last reading time, delay and
refusal count. `kyubi --config PATH sites` gives the same page shape for one plant without
opening a listener. Delay is the age of the newest copied reading, including quiet periods.
`operation: revoke` with the original log on the admin route stops that box, even on an
existing connection; approvals and revocations retain who and when in the bounded registry.

## When something goes wrong

A disconnect or slow central copy leaves the plant's bookmark behind; it retries the same
sealed bytes. Only a matching durable sequence **and** hash advances the bookmark. A lost
confirmation may repeat the current tail identically; an older completed batch, gap, fork,
changed record, wrong site, unapproved/revoked certificate or oversized body is refused and
recorded. The link never skips a record Nexo refused, because the copy may have no holes:
it stops with one alarm naming that record and the cause, and sends nothing after it. Once
the cause is fixed, `kyubi kokonoe resend <name>` lifts the stop and it continues from that
record. Full disk/registry quotas stop acceptance and keep existing evidence. Overlay
storage reports `UnsafeStorage`: leave the guard enabled and run disk/crash checks on the
reviewer's local disk. This cloud machine can run the mTLS and verified-memory checks, but
cannot validate the rehearsal's on-disk crash recovery.
