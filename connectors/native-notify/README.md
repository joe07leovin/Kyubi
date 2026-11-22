# Rule notifications (native-notify)

Sends an approved rule's `notify` actions, sealed in the site's rules log, by e-mail (SMTP),
Microsoft Teams, Slack or a plain webhook. One message per action: the action id is kept in a
sent-ledger, carried as the e-mail Message-ID and the webhook's Idempotency-Key. See
docs/tutorials/036-rule-notifications.md.
