# Read a gRPC service

A service definition works like a menu. It names the calls a service accepts and describes the message each call returns.

## Try it

From the repository root on the build machine, run the installed-package qualification against its loopback simulator.

```shell
python3 tools/build_setup.py -- cargo test --manifest-path crates/native-grpc/Cargo.toml --test main -- installed:: --nocapture
```

On Windows, use `py -3` for `python3`. The test installs the source in a temporary site, browses its points and reads into a disposable sealed log. Look for `test installed_contract ... ok` and `1 passed`.

The simulator publishes its service definition through reflection. The reader calls a unary method, maps its reply to `room`, and seals the reading. The example profile also shows how to select a local `.proto` file, a server-streaming method, and a separate approved unary write.

## When the connection breaks

The qualification interrupts the source and checks its outage records. In a running site, look at the source status for the gap and the return of readings. For a profile edit, start with `connectors/native-grpc/example/site.json` and keep credential values in the referenced secret provider.
