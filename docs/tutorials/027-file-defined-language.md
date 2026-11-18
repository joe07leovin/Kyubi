# Add a JSON shape with a file

A language profile is an address book for a message: it says where its name, value,
time, quality and unit live. Adding another shape changes that address book, not the
collector program. This rehearsal uses a real loopback HTTP listener and a simulated
host that confirms delivery; it does not create a plant log or write to a device.

From the repository root, with the pinned toolchain and Python installed:

```powershell
python tools/build_setup.py -- cargo build -p native-http-in
python crates/kyubi-push-source/tests/probe.py native-http-in --profile config/translation/http.json --fixture config/translation/http-fixture.json
```

Expect `PASS: bounded/authenticated HTTP, partial refusal, sealed-through confirmation,
exact crash replay and drain`. The simulator sends nested JSON with a `reading`
object. The profile selects its value, millisecond time, textual quality and unit.
The HTTP success response waits for the simulated host's confirmation.

Now make a second shape whose object is called `sample`. Only the profile and the
simulator's sample messages change; do not rebuild:

```powershell
python -c "from pathlib import Path; d=Path('target/translation-demo'); d.mkdir(parents=True,exist_ok=True); [(d/n).write_text(Path('config/translation',n).read_text().replace('reading','sample')) for n in ('http.json','http-fixture.json')]"
python crates/kyubi-push-source/tests/probe.py native-http-in --profile target/translation-demo/http.json --fixture target/translation-demo/http-fixture.json
```

Expect the same `PASS` line. The rehearsal captures each file's digest and length in
the existing reviewed-package envelope before starting the process. An installed
package uses its normal review/install flow to capture those pins. A running listener
keeps its compiled profile; editing a file does not silently change it.

Malformed profiles, overlapping selectors, conflicting quality codes and altered
pinned bytes refuse preparation before the listener opens. A malformed message gets
HTTP 400 with a cause; valid siblings still await confirmation. The rehearsal also
kills the process after an offered reading: no success is sent, and the retry keeps
its original bytes. JSON whitespace/key order and CSV quoting normalize on encoding;
only declared fields are encoded, with numeric digits preserved.

The shared ordered log writer seals a translation revision before selecting a new
compiled table. A reading belongs to the last revision before it in log order,
regardless of its source time. Existing collectors are not silently migrated to
this new writer by selecting a profile in this decoder rehearsal.
