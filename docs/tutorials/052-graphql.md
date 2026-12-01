# Read a GraphQL service

A query is like a form with named blanks. The profile supplies the document, and Kyubi sends each input separately as a JSON variable.

## Try it

From the repository root on the build machine, run the installed-package qualification against its loopback simulator.

```shell
python3 tools/build_setup.py -- cargo test --manifest-path crates/native-graphql/Cargo.toml --test main -- installed:: --nocapture
```

On Windows, use `py -3` for `python3`. The test installs the source in a temporary site, browses its points and reads into a disposable sealed log. Look for `test installed_contract ... ok` and `1 passed`.

The simulator returns a page of readings for `room`. The reader follows the profile’s page information until the service says the query is complete. A profile can also select a WebSocket subscription. The separate write executable submits a gateway-approved mutation once.

## When the connection breaks

The qualification interrupts the source and checks its outage records. In a running site, look at the source status for the gap and the return of readings. For a profile edit, start with `connectors/native-graphql/example/site.json` and keep credential values in the referenced secret provider.
