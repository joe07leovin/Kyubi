# Opening a work order in the maintenance system, with a second person

A device write sets a value on a machine. A business write creates a record in another system:
a corrective work order in openMAINT when a pump vibrates. Kyubi treats both the same way. A
person (or a rule) asks, a second person approves or refuses on the Writes screen, the write
gateway sends it once, and Kyubi counts it as done only when it reads the new record back.

Think of a purchase order. One person fills it in, a second signs it, the supplier answers
with an order number, and the order counts as placed only when that number appears in the
supplier's own list.

Only simulators are used here: an openMAINT stand-in on this computer. Nothing is created in
a real maintenance system.

## What a business point says about itself

A business point is a point whose `datatype` is `json`. It names the system (`device`), the
action (`address`) and where the business reader records the system's records (`record`):

```toml
[business_driver]               # the business write package, beside the device driver
adapter = "native-http-json-write"
version = "0.1.0"
digest = "…"                    # as `kyubi adapters install` printed it
settings = "/srv/kyubi/business.toml"
credentials = ["env:OPENMAINT_SESSION"]   # resolved by the gateway, handed to the package

[[points]]
alias = "work-order"
device = "openmaint"
endpoint = "https://cmms.example/cmdbuild/services/rest/v3/"
address = "open-work-order"     # an action the write profile offers
datatype = "json"
minimum = 0                     # limits do not apply to a business point
maximum = 0
max_step = 0
ttl_ms = 600000
observation_age_ms = 60000
write_timeout_ms = 10000
confirmation_timeout_ms = 10000
settle_ms = 600000              # how long the reader has to record the new work order
alarm_not_reached = true
record = { scope = "demo-plant", instance = "maint", entity_kind = "cmdbuild.process.CorrectiveMaint" }
```

`business.toml` names the system's write profile:

```toml
[http_json_write]
profile = "/srv/kyubi/connectors/native-openmaint/write.json"
connect_timeout_ms = "3000"          # not reached in time: nothing was sent
timeout_ms = "10000"                 # no answer in time after sending: uncertain
```

The gateway's settings bound business writes too:

```toml
[business_limits]
parameters_bytes = 4096    # most bytes a request's fields may have
external_id_bytes = 128    # longest id the system may give; a longer one is uncertain
created_ids = 4096         # ids held for read-back at once
```

## The write profile is data

`connectors/native-openmaint/write.json` says what openMAINT offers. Nothing in Kyubi's code
names openMAINT: another system (Maximo, eMaint) is another profile.

- `actions.open-work-order.path`: where the request goes (`processes/CorrectiveMaint/instances`).
- `fields`: what a person or rule may fill in, with each field's kind and bounds
  (`asset`, a whole number; `description`, text up to 2000 bytes; `priority`, 1 to 5).
- `body`: the request, with `"{asset}"` replaced by the asked value.
- `created_id`: where openMAINT puts the new work order's id in its answer (`/data/_id`).
- `revision` (optional): for an action that changes an existing record, the field whose value
  goes in `If-Match`; the system answers 412 when the record changed since it was read.

## Asking for a work order

A requester asks with the record's fields, not a value:

```json
{"id": "wo-1", "target": "work-order",
 "parameters": {"asset": 101, "description": "vibration high, inspect bearing"},
 "issued_at_ms": 1800000000000, "expires_at_ms": 1800000600000,
 "policy_digest": "…", "reason": "pump P-101 vibration high"}
```

A rule asks with the action `{"suggest_work_order": {"point": "work-order", "reason":
"vibration high", "fields": {"asset": 101, "description": "inspect bearing"}}}`, through the
same `native-write-suggest` output as `suggest_write`; it is asked by `rule-<id>` (list it among
the gateway's `requesters`) and never approved by the rule.

The request waits on the Writes screen as "Create in openmaint: open-work-order", with its
fields. An approver approves or refuses it there. Nobody approves their own request.

## How it ends

| What happened | Shown as |
| --- | --- |
| openMAINT answered with the new id | created in the business system |
| the reader recorded a work order with that id | reached |
| the reader did not record it within `settle_ms` | not reached (and the alarm, when asked) |
| a field the profile does not take, or out of its bounds | not sent; nothing reached openMAINT |
| openMAINT answered an error | refused, with its HTTP status |
| no answer in time | uncertain: it may exist; it is never sent again |

The same request again is the same request: the gateway answers with the same receipt and
creates nothing twice.

## Try it

```sh
cargo test -p native-http-json-write          # the package against an openMAINT stand-in
cargo test -p kyubi-gateway --test main -- business_write::   # the gateway end to end
```

The second test runs the gateway with its installed packages, asks for a work order, approves
it, sees it created once, seals the reader's record of it and sees it reached; then a work order
the reader never records (not reached), a field outside the profile (never sent) and a value on
a business point (refused).

## What is not built yet

- A form on the Writes screen for a business record's fields; today a rule or a requester's
  system asks for one.
- Checking openMAINT's attribute names (`CI`, `ShortDescr`, `Priority`) against a live server:
  they follow the CMDBuild REST v3 manual the reader cites. A site with other names changes
  the profile.
