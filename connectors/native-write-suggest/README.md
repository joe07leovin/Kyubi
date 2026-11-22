# Rule write suggestions (native-write-suggest)

A rule never writes. A rule's `suggest_write` action (`{"point": "speed-sp", "value": 46,
"reason": "share the load"}`) is turned into a write request in the write gateway's inbox,
asked by the rule (`rule-<id>`), and waits on the Writes screen for a person to approve or
refuse it, like any other request. The gateway checks the point's limits, sends at most once,
reads back and seals the result.

- The rule must be listed among the gateway's `requesters` (as `rule-<id>`); otherwise the
  gateway refuses it.
- The request's id is the action's id: handed over twice, it is the same request.
- An action already past its time, or retracted, is not handed over.
