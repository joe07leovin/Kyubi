# Try an adapter before connecting equipment

An adapter is like a plug: it fits a source or destination while Kyubi keeps the
same installation, evidence and delivery rules. The two starter packages connect
to their own loopback simulators, so you can try them without a PLC or broker.

## Try it

Open Windows PowerShell in this checkout. With Python 3.13 installed at its
standard per-user location, run:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case template-source
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case template-sink
```

Use your installed Python 3.11+ executable if its location differs. The preflight
prints `OK` for available build tools; the build ends with
`Built declared smoke artifacts`. Each subsequent command starts its own
simulator, reviews and installs the package into disposable state, then exercises
collection or delivery, an outage, restart and log verification. Expect:

```text
PASS template-source/short
PASS template-source/deep
PASS template-sink/short
PASS template-sink/deep
```

`short` and `deep` test two storage path depths. The checks also require peer
version labels in `status` and text `read`; a version the peer does not announce
is shown as `not announced`. Successful fixtures remove their own state. Your
configured connections and saved logs are not used.

## When something goes wrong

`Missing build tool: ...` names the prerequisite to install before retrying.
`FAIL ...; evidence ...` names retained disposable logs; inspect the reported
cause before retrying. A peer outside the declared version range is refused with
the announced and accepted versions. An undeclared destination representation
or an upgrade that drops a previously offered shape is refused too.

To make your own package, follow the [adapter starter guide](../adapter-starter-kit.md).
Changing its protocol implementation belongs in that package, not in Kyubi's engine.
