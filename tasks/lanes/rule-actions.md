# Rule actions: an approved rule's notifications sent by sink packages
Status: BUILT (reviewer 2026-11-21)

Branch: main-work/rule-actions, from main-work/rules-runtime. Never push to main.
Windows, Linux and macOS equally.

## Why
An approved rule's `do: { notify: { target, text } }` is sealed as an ActionRequest in the
site's rules log and never sent (rules-runtime.md: "Notifications are sealed ... but not
delivered; delivery is the outputs' job and stays a known hole").

## Covers / does not cover
Covers: delivering `notify` action requests by email (SMTP), Microsoft Teams and Slack, as sink
packages through the existing sink contract; providers (Teams, Slack, a generic chat webhook,
SMTP) as data; once per action, retried, no duplicate after a restart; retractions and
expiry honoured; the rules log opened to sinks that declare the rules capability.
Not here: writes to the plant (write approval), escalation steps (`step` > 0, refused by the
language today), per-action approval (approval is per rule), a sealed "delivered" record (a new
record kind is core work; delivery is shown by the sink's confirmed position and its ledger).

## Build on
The sink contract and host (kyubi-sink-process: positions, retry and backoff, set-aside,
`Capability::Rules` gate), the rules log the rules role already seals (kyubi-role-rules host),
`ActionRequest` / `ActionRetraction` as they are, the outbound HTTP rules of kyubi-http-sink
(no redirects, bounded bodies, endpoint checks), native-webhook and template-sink as the shape
of a sink package, secrets by reference, package cards (screens).

## Build (each step pushed)
1. Rules log to sinks: the rules role attaches the configured sink connections that declare
   the rules capability to its rules log (one supervisor per connection, the same host code as
   the raw log's outputs); a sink without the capability is refused as today.
2. `native-notify` (one package, providers as data): reads ActionRequest and ActionRetraction;
   sends `notify` requests whose `target` is one of its connection's targets; providers in
   `connectors/native-notify/providers/*.toml` (transport `http-json` with a body template for
   Teams, Slack and a generic webhook; transport `smtp` for email: host, port, STARTTLS or TLS,
   from, to). Every other record is passed (confirmed without sending).
3. Once, never twice: a durable sent-ledger per connection keyed by `action_id` (bounded,
   oldest dropped past the settings cap) written before the batch is confirmed; a request
   already in it is not sent again after a restart; e-mail carries a Message-ID made from the
   action id, chat posts carry it as their idempotency key where the provider takes one. A
   request past `valid_until_wall` at send time, or retracted before it is sent, is not sent
   and is recorded as such in the ledger.
4. Tests against local SMTP and webhook simulators: one send per action across a crash between
   send and confirmation (the window is measured and named), refusal and retry, expiry,
   retraction, hostile provider data, secrets never in logs.
5. Tutorial; screens show the package's card (picture and tags).

## What breaks (rules 14)
- Crash between send and ledger write: at most one duplicate, measured; the receiver-side key
  (Message-ID, idempotency key) lets it drop it.
- Provider down: retried with the host's backoff; set aside after `refusals_in_row`.
- Flood: a rule's budget and cooldown already bound requests; the package bounds batch and
  message size from settings.
- Hostile provider file or settings: refused at validation, never a crash; no URL with
  credentials, no redirects.

## Settings, not code
Providers, body templates, ledger size, message size, timeouts: package data and connection
settings. Secrets (SMTP password, webhook URL token): references only.

## Don't
Touch kyubi-core or the contract crates. A second sink host, retry loop or position store.
Send anything a rule did not seal.

## Check
`python3 tools/affected.py`; package conformance (sink contract), crash/restart tests,
simulators; tutorial followed.

## Decisions taken as the safer option
- Delivery is at least once with receiver-side keys and a sender ledger; exactly once across a
  crash between send and record is not possible without the receiver, and the window is named.
- No sealed "delivered" record (new record kind = core); the ledger and the confirmed position
  are the evidence.

## Result

| Step | Commit | What |
|---|---|---|
| 1 | 0694a19c | rules role starts outputs declaring the rules capability on its rules log (same host: positions, retries, set-aside) |
| 2-3 | bce530a1 | native-notify: webhook, Teams, Slack, e-mail (SMTP); providers as data; sent-ledger by action id; expiry and retraction honoured |
| 5 | 6399fc72 | tutorial 037 |

| Check | Result |
|---|---|
| native-notify tests | sent once across a re-delivered batch; text cannot change the body shape; e-mail Message-ID from action id; unsafe settings refused before connecting, no secret in errors; other records confirmed without sending; ledger cap, reopen, oldest dropped |
| kyubi-role-rules | 37 passed |
| Affected run (head 6399fc72, 1674 s) | 406 files, 84 crates; fmt, clippy, architecture ok; tests: only `run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (expected storage refusal); web: only the Cypress binary missing |
| Not covered | crash between send and ledger write: at most one duplicate, dropped by the receiver key (Message-ID, idempotency key); no sealed "delivered" record (core) |

| Affected run after merging main (head ec7fb1f1, after 1292 s) | Result |
|---|---|
| fmt, clippy, architecture | ok |
| tests | only `collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (expected storage refusal) |
