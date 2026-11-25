# Lane: list-settings

Branch `main-work/list-settings` from `origin/main-work/test`. The owner's MQTT source was refused
("settings refused: expected value at line 1 column 1"): a list setting (Topic filters) reached
native-mqtt-in not as the JSON array it parses; and the line `["spBv1.0/CSGroup/#"]` was
refused as "starts or ends with a space".

## Fixed

| What | How | Proof |
|---|---|---|
| List settings always sent as the package's JSON array | `sendable()` turns every list field into a JSON array (entries trimmed, empty ones dropped) on every send path: a new connection's settings and a saved connection's changes, whether typed, pasted or drafted | fields.test: `asList`, `sendable` |
| Windows line ends and a pasted JSON array | `typedLines()`: splits on `\r?\n`; a whole JSON array typed or pasted is read as its entries; no false "space" error | fields.test; Cypress sources-add types `["spBv1.0/CSGroup/#"]`, then two lines: no line problem, and the settings edit sends `["spBv1.0/CSGroup/#","plant/line-2/#"]` |
| Lists of objects are not lines | `isListField` only for arrays of strings (telegraf's measurement objects stay as written) | fields.test |
| Every shipped adapter's list fields | for each `connectors/*/setup.toml` field read as a list (7 adapters), the form shows its default one per line and sends back exactly the JSON array that adapter ships and reads, with Windows line ends too | fields.test (contract over the shipped files) |
| The cause instead of "Kyubi cannot keep this as it stands" | a refused test or browse shows the cause the engine recorded in the draft: "The test did not pass: settings refused: …" | ConnectionStep.test |
| Cypress login | the shared login waited for a fault band that set-up pages no longer show; it now takes the step page too; sources-add goes to `step=sources` (steps are named) after seeding a name and schema once (the disposable engine keeps 8 jobs per run) | sources-add 3 ok |

## Not changed (for the owner)

1. Field kind: the contract has no `list` kind; lists are still recognised by "JSON array" in the
   package's help. The generic Connect/Discover form (owner-approved next) replaces typing topics.
2. design-system.cy.ts still has 14 failures on main-work/test before this lane (18 before
   the login fix): Ask's "New" button, the recovery key, and login on Home in that spec. They
   are in the owner's live-test list, handled next.

## Result

| | |
|---|---|
| Web | vitest setup 41 ok; lint, types, build ok; Cypress sources-add 3 ok |
| Engine | front-door 47 ok (simulated reader has a Topic filters list field) |
