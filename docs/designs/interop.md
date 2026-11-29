# Parts that must work together (owner 2026-11-29)

Status: rule, binding on every lane and every merge.

## Why
On 2026-11-28/29 every link of the owner's flows failed in turn although each part passed its
own tests: the drawing's Confirm, the log's acknowledged head, the generator, the pipes, and
then Kyubi's own publisher (MQTT 3.1.1, retained states) against Kyubi's own broker (MQTT 5
only, no retained states). Each part was tested against a fake partner and merged on its own
green; nothing proved the parts together.

## The rules
1. **One table of what Kyubi speaks.** `config/interop.toml` lists every protocol Kyubi both
   sends and receives, and for each the versions and features each of our parts supports
   (client and server side). A part's code reads its own row; a part may not support less than
   its row says. Adding or dropping a version is a change to this one file.
2. **Our parts are tested against each other, not only against fakes.** For every protocol in
   the table with a Kyubi client and a Kyubi server, an interop test runs the real client
   against the real server for every version both claim, with the features both claim (for
   MQTT: connect, publish QoS 0/1, retained, subscribe, reconnect). It runs on every merge that
   touches either side.
3. **Industry versions first.** A server Kyubi ships accepts what plant equipment and SCADA use
   in practice (MQTT 3.1.1 and 5, retained states), not only what our first slice needed.
4. **Each owner flow has one end-to-end test with real parts**, run on the mini, and a merge
   touching a flow's parts is blocked while it fails:
   - a DEXPI drawing confirmed, its machines and pipes in the model, FUXA generated from it;
   - adding a site, sources to sign;
   - live values from a source through Kyubi's publisher and broker to a subscribing screen.
5. **Third-party versions only go down.** The number of crates built in more than one version
   (`cargo tree -d`, 89 lines on 2026-11-29) is a ratchet: a merge may lower it, never raise it.
6. **Done means the flow works on the plant**, not that a part's tests pass.

## Owners
- Rules 1-3 for MQTT: Claude (broker accepts 3.1.1 and retained states; interop test).
- Rules 4-5: the audit lane, before any new row.
- Rule 6: the reviewer, at every merge and status report.
