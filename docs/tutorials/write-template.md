# Write to a device only through an approved package, and check it really changed

Think of a bank transfer that needs a second signature and a statement line.
The request is written down and countersigned before the money moves, the bank
sends it once, and you only call it done when the statement shows it. If the
bank's answer gets lost, you do not send it again; you look at the statement.

The gateway works the same way. A write package (here, the starter template)
does one bounded attempt on a small loopback register device. The gateway seals
the request, the approval and the attempt first, sends once, and calls the write
**Confirmed** only when a newer normal reading shows the value. An unclear answer
stays **Uncertain** and is never sent again by itself.

## Try it

From the repository root, with the pinned Rust build tools and Python 3.11+
(`$python` is your Python executable; on Linux or macOS use `python3` and
drop the `.exe` suffixes):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build -p template-write
```

**1. The simulator on its own.** Start the loopback register device:

```powershell
.\target\debug\template-write.exe --simulate 127.0.0.1:18950 register-1
```

It prints `READY 127.0.0.1:18950`. In a second window, read and write it the way
the package does (one line each way):

```powershell
& $python -c "import socket; s=socket.create_connection(('127.0.0.1',18950)); f=s.makefile('rw'); [print(f.write(l+'\n') and f.flush() or f.readline().strip()) for l in ['read register-1','write register-1 5','read register-1']]"
```

You see `0`, `ok`, `5`. Stop the simulator with Ctrl+C. This direct poke has no
approval and no audit; only the gateway drives the package in a real setup.

**2. The gateway against the simulator.** The shared write suite installs the
package through the normal review path, starts a fresh simulator and the real
gateway runtime, and plays the normal source by sealing what the device holds:

```powershell
& $python tools/build_setup.py -- cargo test -p template-write --test conformance -- --nocapture --test-threads=1
```

Among the gateway's JSON result lines you see, one case per line:

- `confirmed by readback; writes received: 1` — one approved write, Confirmed
  once the reading shows it.
- `readback still shows 0: Uncertain, never Confirmed` then `readback shows 1:
  Confirmed` — the device accepted, but Confirmed waits for the reading.
- `simulator cut after send: Uncertain; writes received: 1, never retried` —
  the simulator is cut between send and readback.
- `gateway killed between send and readback: Uncertain after restart; writes
  received: 1`.
- `same request twice: Confirmed; writes received: 1`.
- `expired approval: Refused(Expired); used approval: no second write`.
- `device holds the write; sealed so far: Attempt only` — nothing reached the
  device before its intent was sealed.

and `test result: ok. 10 passed`.

## When it goes wrong

- A package that is not listed under `[[writers]]` with its exact installed
  digest, or that is not a write package, is refused when the gateway starts:
  `write package ... with the approved digest is not installed` or `... is not a
  write package`. Nothing is launched.
- A target whose range exceeds what the package declares is refused at start:
  `target point allows values outside its package's declared range`. A request
  outside the target's range ends `Refused(OutOfRange)` with no attempt.
- If a case fails, its message names the state it waited for and the results it
  saw, for example `unclear never reached ["Uncertain"]; saw [...]`.

To build your own write package, copy `crates/template-write` and
`connectors/template-write` under a new name, rename the package, binary, crate
references and file paths inside those two folders, and replace the register
protocol and simulator. Keep `tests/conformance.rs` and its one
`write_contract_tests!` line unchanged.
