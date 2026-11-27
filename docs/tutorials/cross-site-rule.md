# Rehearse a supply shortfall across two sites

Hashi compares the two plants' sealed notebooks. If the supplier's flow stays below the customer's demand for one day, the rehearsal shows when a ticket would be due at the supplier. A missing page holds the decision open.

## Try the simulator case

On the mini, through the normal check runner, the following test exercises a known deficit twice and compares both original seal positions and the exact event time of the ticket.

```sh
cargo test -p kyubi-role-central replay_emits_one_ticket_due_after_one_day_with_both_original_positions
```

Expect one passing case. Its simulated readings start at time zero with supply 4 and demand 7 in the same unit. The first ticket is due at 86,400,000 ms. Running the calculation on the same evidence produces the same result.

## Rehearse a captured interval

Use the verified local copies obtained in [Two plants, one verified view](nexo-link.md). Select one numeric channel at each site. Copy the full channel IDs from the actual source mapping. Both inputs must report good quality and use the same unit. For example, save this rule as `supply.toml`, replacing the two placeholder IDs with the respective 64-digit hexadecimal channel IDs.

```toml
id = "delivery-deficit"
relation = "supplies"
delay_ms = 86400000
hold_ms = 60000
max_observations = 200000

[ticket]
action = "maintenance-ticket"
target = "pilot-maintenance"
entity = "work-order"
policy = "<64-digit digest of the supplying site policy>"
valid_for_ms = 3600000

[supply]
site = "plant-one"
collector = "box-one"
channel = "<supply-channel-id>"
unit = "m3/h"

[demand]
site = "plant-two"
collector = "box-two"
channel = "<demand-channel-id>"
unit = "m3/h"
```

Set `CENTRAL_DIR` to Hashi's state directory containing `copies/`. Set `START_MS` and `END_MS` to the UTC millisecond boundaries of a captured interval beginning before the deficit. Keep the two copy heads with the output.

```sh
kyubi cross-site-replay --rule supply.toml --directory "$CENTRAL_DIR" \
  --from-ms "$START_MS" --to-ms "$END_MS"
```

The first JSON line identifies the relation and copy heads. Following lines identify the source positions used in each result. Look for `confirmed` when flow meets demand, `deficit` while it falls short, and a single `ticket_due` for each continuous day-long shortfall. That line names the supplying site, incident and action ID. Rehearsal does not send a ticket.

If a copy has not reached the interval end, the result lists the incomplete sites. Let the link catch up and repeat the identical interval. A gap, an expired held sample or a reading without good numeric evidence yields an unknown interval and breaks the day count. A seal mismatch or exhausted observation budget stops the rehearsal with an error.

## Activate the reviewed rule and collect its ticket

In the signed rule definition, put the rehearsed binding under `cross_site` in the canonical YAML. Use the same input sites, channel digests, units, ticket target, policy and timings as the rehearsal. For example, the definition for the binding above has this shape:

```yaml
schema: kyubi.rule/v1
id: delivery-deficit
version: 1
about: Compare delivered flow with the receiving site's demand
owner: role:operator
tests: rules/delivery-deficit.test.yaml
cross_site:
  id: delivery-deficit
  relation: supplies
  supply: {site: plant-one, collector: box-one, channel: "<supply-channel-id>", unit: m3/h}
  demand: {site: plant-two, collector: box-two, channel: "<demand-channel-id>", unit: m3/h}
  hold_ms: 60000
  delay_ms: 86400000
  max_observations: 200000
  ticket: {action: maintenance-ticket, target: pilot-maintenance, entity: work-order, policy: "<policy-digest>", valid_for_ms: 3600000}
```

Receive the signed export with `kyubi rules receive "$SIGNED_EXPORT"` using the configured trust keys. This proposes a local version. Have an authorized person approve that version in Rules. Select the local version number shown there in `activation.toml`. Keep the start time fixed across evaluations.

```toml
rule_id = "delivery-deficit"
version = 1
central_id = "central-one"
directory = "/srv/hashi"
from_ms = 1795651200000
outbox_capacity = 10000
```

Run the evaluation after both copies reach the selected end time. An unavailable rule book, a draft, a pause or a different running version stops evaluation. A due ticket prints a `sealed_action` receipt after its outbox position is acknowledged. Record its sequence and hash.

```sh
kyubi cross-site-evaluate --activation activation.toml --to-ms "$END_MS"
```

At the supplying site, import the acknowledged central rules outbox from the site's trusted read-only copy or mount. Configure a dedicated local inbox and the site's current policy digest in `pickup.toml`. The receiving site must keep the trust settings and replica under its own administration.

```toml
central_replica = "/srv/sato/copies/central-rules"
central_id = "central-one"
site = "plant-one"
collector = "box-one"
inbox = "/srv/sato/cross-site-ticket-inbox"
policy = "<64-digit digest of the supplying site policy>"
central_capacity = 10000
inbox_capacity = 10000
```

```sh
kyubi replica import --from "$CENTRAL_OUTBOX_MOUNT" --to /srv/sato/copies/central-rules
kyubi cross-site-pickup --settings pickup.toml --sequence "$SEQ" --hash "$SEAL" --event-ms "$SITE_EVENT_MS"
```

The pickup receipt gives the original central seal and the supplying site's inbox seal. Repeat while the request is valid to see the same local sequence and hash. A mismatched central seal, foreign site, changed policy or expired request stops pickup. The receipt proves durable local acceptance of a ticket request. Confirmation from the maintenance system requires its own delivery receipt.
