# Send a rule's notifications by e-mail, Teams or Slack

An approved rule that says `do: { notify: { target: operators, text: "..." } }` seals a notify
action in the site's rules log. The `native-notify` output sends each one to the people behind
that target, once: by e-mail (SMTP), Microsoft Teams, Slack or a plain webhook.

## Set it up

1. Install the package like any output (`kyubi adapters install`), built from
   `crates/native-notify` with its `connectors/native-notify` data.
2. Add an output on it with `kyubi connections template` and fill in:
   - `provider`: `slack`, `teams`, `webhook` or `smtp` (connectors/native-notify/providers.toml).
   - `targets`: the notify targets this output sends, comma between, for example `operators`.
   - Chat and webhook: `webhook_url`, a secret reference to the incoming webhook address, for
     example `env:KYUBI_NOTIFY_WEBHOOK_URL`.
   - E-mail: `smtp_host`, `smtp_port` (587 STARTTLS, 465 TLS), `smtp_tls` (`starttls` or `tls`),
     `smtp_ca_file` (the server's CA, PEM), `mail_from`, `mail_to`, and `username` / `password`
     as secret references if the server wants a login. `smtp_tls = "none"` only works with a
     server on this computer.
3. Start `kyubi run`. The rules role starts every output that declares the rules capability on
   its rules log; the raw readings outputs are unchanged.

## What you get

- One message per action. The action id is the e-mail's Message-ID and the webhook's
  `Idempotency-Key`; the output keeps a sent-ledger in its data folder, so a batch delivered
  again after a restart is not sent again.
- An action retracted before it is sent, or past its `valid_for`, is not sent; the ledger says
  `retracted` or `expired`.
- A provider that is down is retried with the output's backoff and set aside after repeated
  refusals, as every output.
- A rule's text cannot change the message's shape: it is put inside the provider's JSON as a
  string.

## Add a provider

Give the package a `providers.toml` of your own (package data) with one more entry:

```toml
[[providers]]
id = "our-chat"
transport = "http-json"
body = '{"message": "{text}", "from": "{rule}", "key": "{action_id}"}'
```

Placeholders: `{text}`, `{rule}`, `{site}`, `{target}`, `{action_id}`.

## What goes wrong

- **Nothing is sent.** The rule's target is not in the output's `targets`, or its action is
  not `notify`: other actions are passed over.
- **One duplicate after a crash.** Kyubi stopped between sending and recording it; the
  receiver can drop it by the Message-ID or Idempotency-Key.
