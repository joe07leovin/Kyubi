# Bring the builder's names with a file

A symbol export is like the labels on a wiring diagram: it explains addresses
without changing the machine. Kyubi keeps the original file by its hash and
proposes its labels. Connecting or importing never approves their meaning.

## Try it

In PowerShell at the checkout root, build the reader and create disposable state
(no controller or Docker needed). Use your Python 3.11+ path if different:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p kyubi-bin -p template-names
$demo = Join-Path $env:TEMP ('kyubi-names-' + [guid]::NewGuid())
New-Item -ItemType Directory $demo | Out-Null
$config = Join-Path $demo 'channels.toml'
& $python -c "import runpy,sys; from pathlib import Path; h=runpy.run_path('tools/configuration.py'); p=Path(sys.argv[1]); p.write_text(h['document']('names-demo',p.parent/'state'),encoding='utf-8')" $config
$cli = (Resolve-Path target/debug/kyubi.exe).Path
$reader = (Resolve-Path target/debug/template-names.exe).Path
$package = Join-Path $demo 'package'
New-Item -ItemType Directory $package | Out-Null
Copy-Item $reader $package
$sha = (Get-FileHash $reader -Algorithm SHA256).Hash.ToLowerInvariant()
$manifest = & $reader --package-manifest 'template-names.exe' $sha (Get-Item $reader).Length
[IO.File]::WriteAllText((Join-Path $package 'adapter.toml'), ($manifest -join "`n"))
$review = & $cli --config $config adapters review $package --json | ConvertFrom-Json
& $cli --config $config adapters install $package --confirm $review.review --trust-code
$candidate = Join-Path $demo 'reader.toml'
& $cli --config $config connections template $candidate --adapter template-names --version 0.1.0 --id names
$review = & $cli --config $config connections review $candidate
$digest = ($review | Where-Object { $_ -like 'Review digest: *' }) -replace '^Review digest: ', ''
& $cli --config $config connections apply $candidate --confirm $digest
$file = Join-Path $demo 'symbols.tsv'
Copy-Item connectors/template-names/sample.tsv $file
& $cli --config $config names import --reader names --device plc --source drawing $file
& $cli --config $config names show
& $cli --config $config names import --reader names --device plc --source drawing $file
```

Expect `Names proposed`, then a table containing `drawing`, `Pump_Flow_PV`,
`Feed flow` and an evidence SHA-256. The repeated import says `Already captured`.
Change a source label, keeping its address:

```powershell
& $python -c "from pathlib import Path; import sys; p=Path(sys.argv[1]); p.write_bytes(p.read_bytes().replace(b'Pump_Flow_PV',b'Pump_Flow_Actual'))" $file
& $cli --config $config names import --reader names --device plc --source drawing $file
& $cli --config $config names show
& $cli --config $config names candidates
& $cli --config $config names review --by Joe
```

Expect `Pump_Flow_Actual` and `Changed; proposal`. The ordinary mapping review
shows the source choices; exit without applying for this trial. A different
`--source` keeps both choices; an empty export flags vanished labels without
removing them. `names feedback` records per-source confirm/correct counts only
from explicitly reviewed, applied rows. It does not approve or weight anything.
Addresses must exactly match the target connection; no address translation is
guessed. A watched folder uses the reader connection's `directory`, `device`
and `extension` settings, then `kyubi run` polls it on the existing reload tick.

## When something goes wrong

Unknown readers ask you to install/configure first. Wrong encoding says `not
UTF-8`; malformed or oversized content says the reader refused it and preserves
its cause. Prior proposals remain and exact original evidence stays in
`$demo/state/source-names/evidence`. Budget exhaustion stops intake visibly;
retained files are never silently deleted. The source file is never written.
For the automated file-change/folder checks, run:

```powershell
& $python tools/build_setup.py -- python tools/smoke/run.py --case template-names
```

Expect `PASS template-names/short` and `/deep`; failures name retained evidence.
