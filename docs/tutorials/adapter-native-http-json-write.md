# Writing to a business system: update-or-create by a key, and linking records

The business write package sends approved commands to a system that answers JSON over HTTP.
Besides "create one record" it can now take any HTTP verb, find a record by a key before
writing (update it when it is there, create it when it is not), and link two records using the
ids the earlier calls gave back. Every request still comes from one approved command through
the write gateway; nothing here writes on its own.

Think of a filing clerk with a card index. Asked to file "pump P-7 in building B-1", the clerk
looks up the building card and the pump card by their codes, makes whichever is missing, and
writes "P-7 stands in B-1" on the building card, unless it already says so. Asked twice, the
clerk does nothing new the second time.

Only a simulator is used here: a CMDBuild REST v3 stand-in inside the test. Nothing reaches a
real openMAINT.

## The profile is data

`connectors/native-openmaint/cards.toml` says what openMAINT offers; no code names openMAINT.
A profile may be JSON (as `write.json`, which still works unchanged) or TOML.

- `auth`: how requests prove who sends them: `basic`, `bearer`, `api_key` (header or query),
  `oauth2_client_credentials`; every secret is a reference such as `env:OPENMAINT_SESSION`. A
  value written inline is refused when the profile is read.
- `actions.upsert-equipment.upsert.lookup`: where to look for a card by its `Code` (the key is
  placed inside a JSON filter, escaped, so a key cannot change the filter), and `key`, the
  field every card found must really hold.
- `create` (POST, with `created_id`) and `update` (PUT to `{id}`): the two ways to write.
- `actions.place-equipment.steps`: two upserts named `building_id` and `equipment_id`; then
  `link.exists` (is the relation already there?) and `link.create` (make it from both ids).

The limits are settings, in `connectors/native-http-json-write/http.toml`: in-flight requests,
answer and header bytes, pages a lookup may read, retry (only a refused connection, or a 429
or 503 with `Retry-After`, at most `max_attempts`) and the rate limit (`requests` per
`window_ms`). A point's own `connect_timeout_ms` and `timeout_ms` still apply.

## Try it

```sh
cargo test -p native-http-json-write --test main -- cards::
```

You see `test result: ok. 7 passed`. The tests open the openMAINT profile against the
stand-in and check that:

- an equipment card is created once and then updated, never doubled (`GET POST`, then
  `GET PUT`);
- placing equipment creates both cards and one `BuildingEquipment` relation from their ids;
  sent again, it only looks (`GET PUT GET PUT GET`) and creates nothing;
- 60 commands at once give 60 cards, one per code.

```sh
cargo test -p native-http-json-write --test main -- core::
cargo test -p kyubi-http-common
```

You see `4 passed`, then `24 passed` and `2 passed`: every verb with Basic authentication,
templates that keep a hostile value in its place, bounded retry, paging over a thousand pages,
OAuth2 tokens renewed before they expire, TLS and client certificates.

## When it goes wrong

| What happened | Shown as |
| --- | --- |
| a field outside the profile, a key with a control character | not sent |
| two cards hold the same code | not sent: which one to update is unknown |
| the system ignores the filter and returns other cards | only the card holding the key is used |
| the lookup answer is not JSON, or too big | not sent: the target does not answer as its profile says |
| the system refuses (error status, wrong session) | refused, with its status |
| created, but the answer holds no id | uncertain; never sent again |
| the cards were written, then the link failed without an answer | uncertain |
| no connection | not sent (retried up to `max_attempts` first) |

## What is not built yet

- The openMAINT routes and attribute names follow the CMDBuild REST v3 manual and are proven
  against the stand-in only, not a live server.
- Reading still goes through the business reader (`native-rest-business` and the vendor
  profiles); this package writes. Polling with change detection exists as a shared piece
  (only new or changed records are passed on) but no package schedules it yet.
