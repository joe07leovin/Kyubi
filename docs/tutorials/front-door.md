# Try the front door

The door is like a reception desk: a badge identifies the visitor, and the visitor's
role lists which rooms they may enter. This walk-through uses a simulator only;
the real engine is not connected and no machine commands can be sent.

From the repository root, start the simulator in one terminal. The example token
below is disposable demonstration data, never a production credential.

```sh
export KYUBI_FRONT_DOOR_TOKEN=front-door-demo-token
python tools/build_setup.py -- cargo run -p kyubi-front-door --features test-support --example front_door -- 127.0.0.1:9470
```

Expect `READY 127.0.0.1:9470 (simulator only; no real engine)`. In a second terminal:

```sh
export KYUBI_FRONT_DOOR_TOKEN=front-door-demo-token
curl --noproxy '*' -sS -H "Authorization: Bearer $KYUBI_FRONT_DOOR_TOKEN" http://127.0.0.1:9470/health
curl --noproxy '*' -sS -H "Authorization: Bearer $KYUBI_FRONT_DOOR_TOKEN" -H 'Content-Type: application/json' -d '{"operation":"status"}' http://127.0.0.1:9470/v1/look
curl --noproxy '*' -sS -i http://127.0.0.1:9470/health
```

The first answer is `{"state":"healthy","at_ms":1763140000000}`. Status reports
`"phase":"running"`, two sealed values, sixteen payload bytes and one simulated
source. The final request has no badge: expect HTTP 401 and
`{"error":"unauthorized","message":"Login required or credential not accepted"}`.
Reads leave these observations unchanged. Stop the first terminal with Ctrl+C.

Addresses, grants and bounds live in `config/front-door.toml`; simulated evidence
comes from `config/front-door-fake.toml`. An unresolved credential prevents startup.
A busy caller receives HTTP 429 (`try_later`); a slow engine receives HTTP 504.
A remote address refuses startup without both encryption and login. The default
address is local to this computer. These checks do not demonstrate a deployed
service or a connection to the real engine.
