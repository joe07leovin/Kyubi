# What Kyubi checks before it trusts a file or a release

Think of a goods-in dock. Every delivery has a packing list that must match what is on the
pallet; anything that arrives is checked in a cage before it goes into the store; and the
cage has no door to the rest of the building. Kyubi does the same with its releases (the
packing list is the SBOM), with the files people import (the cage is a confined process and a
quarantine), and with every parser it has (each is shaken with hostile input on every build).

## The packing list (SBOM)

```powershell
python tools/sbom.py write --profile edge-screen --out dist/kyubi.cdx.json
python tools/sbom.py verify dist/kyubi.cdx.json --profile edge-screen
```

It ends `SBOM dist/kyubi.cdx.json: verified`. Remove one component from the file and run
`verify` again: it prints `SBOM: ships but is not listed: pkg:cargo/...` and fails. Every
release writes and verifies one this way; the program, every installed package and, when the
screens ship, their web parts are all in it.

## Shaking every parser

```powershell
cargo test -p kyubi-clr --test main contract::hostile
```

Every CLR language is shaken with hostile input as part of the proof it already passes;
protocol frames, Sparkplug payloads, workbooks and rule documents have their own `hostile`
tests. For a long run: `$env:KYUBI_FUZZ_ROUNDS = 100000` before the same command.

## The cage: a workbook is opened where it can do no harm

```powershell
kyubi mapping import draft.xlsx --by you
```

The workbook's file is opened by a separate Kyubi process that can open no network
connection (on Linux), has little memory and time, and hands back only the cells. A damaged
file says `is not an .xlsx workbook` once and nothing is stored.

## Quarantine and a scanner

With no scanner, the import says `draft.xlsx: not scanned: this site has no scanner
(scan.toml)`. To scan with ClamAV, install ClamAV (its daemon on `127.0.0.1:3310`), install
the `native-clamav-scan` package, and write `scan.toml` beside the configuration:

```toml
package = "native-clamav-scan"
version = "0.1.0"
digest = "<the digest kyubi adapters list shows>"
```

Then a clean file says `scanned by ClamAV ..., nothing found.`; a flagged one is never read
and stays in the state folder's `quarantine/flagged` with what was found; if ClamAV does not
answer, the file waits in `quarantine/held` and nothing is imported.

## When something goes wrong

- `the scanner native-clamav-scan cannot be started`: the package in `scan.toml` is not
  installed with that version and digest (`kyubi adapters list`).
- `could not check it (clamd is not answering ...)`: start ClamAV's daemon, then import again.
- On Windows and macOS the workbook process is separate and bounded, but its network is not
  yet denied; Linux denies it.
