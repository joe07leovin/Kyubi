# Writing a value to the plant, with a second person

Think of a bank transfer that needs two signatures. One person fills in the form, a second
signs it, and the bank sends it once, checks the money arrived, and keeps a stamped copy of
everything. A form nobody signed in time is torn up, never sent late. Kyubi's write path is
the same: a person (or a rule) asks for a value on a writable point, an approver approves or
refuses it on the Writes screen, and the write gateway checks the limits again, sends once,
reads the value back and seals how it ended.

Only simulators are used here. Nothing writes to a plant device.

## What a point says about itself

A writable point lives in the gateway's settings file:

```toml
dispatch_per_second = 2       # shared ceiling across all points; top level, before tables

[[points]]
alias = "speed"
device = "pump-1"
address = "pump-1/speed_sp"
datatype = "f32be"            # what the point holds: i16be (default), u32be, f64be, bool, ...
minimum = 30.0                # limits and step in the point's own value
maximum = 50.0
max_step = 10.0
ttl_ms = 600000               # how long a request may wait
writes_per_s = 4              # approvals per second this point takes
pv = "pump-1/speed_pv"        # the process value it drives (optional)
tolerance = 0.5               # how close the process value must come
settle_ms = 5000              # and how soon after the read-back
alarm_not_reached = true
```

The screens name the gateway's inbox (`write_inbox` in screens.toml), and the gateway's intake
is the Writes screen intake (`kyubi-command-inbox`) reading that folder. Only Kyubi may open
the folder; the intake refuses one other users can open.

The shared dispatch ceiling and each point's `writes_per_s` both apply. Omitting the new
field inherits the value in `config/gateway-operating.toml`; zero and invalid values refuse
startup. The gateway captures it when loading its policy. Review and restart a disposable
gateway to activate a change, then use fresh requests and approvals for that policy digest.
Editing desired settings does not enlarge the running gateway's allowance.

Reader limits are captured too: `learning_pack_bytes` in `screens.toml` bounds aggregate
learning-pack input. Older site settings inherit newly introduced fields from shipped data;
an explicit zero byte budget refuses. A pack beyond its captured budget is left out with its
cause, and its file is not changed.

For SQL-family packages, credential purposes come from the package's `credentials.toml`
declaration or an explicit profile override. Field names never imply password, username or
token. A renamed reference keeps its declared purpose and byte limit; missing, unknown or
conflicting declarations refuse. Secret values remain in the existing referenced store.

## Try it

Run the end-to-end check. It starts the in-repo broker, installs the Sparkplug write package,
runs the real gateway and plays the device:

```powershell
python tools/build_setup.py -- cargo test -p kyubi-gateway --test write_path
```

It ends with `test result: ok. 1 passed`. What it walks through, in order:

| Step | What you would see on the Writes screen |
| --- | --- |
| Ask for 5, approve | read back, and the process followed |
| Ask for 1000 | refused at review (outside the range) |
| Ask for a point that is not writable | refused at once |
| Two people ask for the same point | the second is busy; with Replace, the first is cancelled and the new one waits for approval |
| Refuse | refused by the approver, never sent |
| The process does not follow | read back, but the process did not follow in time (and the alarm line) |
| The device is silent | sent, result unknown: the point stays claimed until a person checks |
| Approved while the point is busy, then too late | not sent: expired |
| The gateway crashes with an approval waiting | after the restart: not sent (an old approval is never a permit) |
| The same request after the restart | the same answer; the device got exactly three writes |

The policy boundaries can also be checked without a device:

```powershell
python tools/build_setup.py -- cargo test -p kyubi-gateway dispatch_policy_tests
python tools/build_setup.py -- cargo test -p kyubi-sql-sink declaration_tests
python tools/build_setup.py -- cargo test -p kyubi-role-screen front_door_learning::policy_tests
```

Expect the non-default global/target budget, renamed credential-purpose, captured pack-byte
budget and legacy-settings cases to report `ok`. None opens a production connection.

To see the screen itself, start the fake engine (`python tools/first-slice/check_web.py`
serves it) and open Site › Writes: Approve and write, Refuse, and Ask for a value with the
point's limits shown as you type.

## A rule that suggests a write

A rule never writes. Its action `{"suggest_write": {"point": "speed", "value": 46,
"reason": "share the load"}}` becomes a request asked by `rule-<id>` (list it among the
gateway's `requesters`) through the `native-write-suggest` output, and waits for a person
like any other.

## When something goes wrong

- Nothing happens when you approve: the gateway is not running (the screen says so), or its
  policy changed since you looked (the screen asks you to look again).
- "value does not fit the point's datatype": a whole number for an integer point, within
  its type.
- "sent, result unknown": check the device by hand; Kyubi will never send it again by itself.
