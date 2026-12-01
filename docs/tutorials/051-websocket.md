# Subscribe to a WebSocket feed

A subscription is like a radio tuned to one station. Kyubi keeps listening on the open connection and sends the subscription again when it reconnects.

## Try it

From the repository root on the build machine, run the installed-package qualification against its loopback simulator.

```shell
python3 tools/build_setup.py -- cargo test --manifest-path crates/native-websocket/Cargo.toml --test main -- installed:: --nocapture
```

On Windows, use `py -3` for `python3`. The test installs the source in a temporary site, browses its points and reads into a disposable sealed log. Look for `test installed_contract ... ok` and `1 passed`.

The simulator streams changing values for `room`. The reader maps each frame, retains the latest accepted value for each selected point, and reports a disconnect to the host. The sample profile sets the heartbeat, pong deadline, frame size and message size.

## When the connection breaks

The qualification interrupts the source and checks its outage records. In a running site, look at the source status for the gap and the return of readings. For a profile edit, start with `connectors/native-websocket/example/site.json` and keep credential values in the referenced secret provider.
