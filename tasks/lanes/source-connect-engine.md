# Lane: source connect, engine side

Branch `main-work/source-connect-engine` from `main-work/sql-current`. Owner approved
docs/designs/source-connect.html on 2026-11-24 (stamped in the file); the screen is Codex's
(main-work/ux-source-connect). The engine already had almost everything the form needs: the
package's fields, secrets with who and when, certificates with subject and expiry, Test (reads a
sample, never writes), Browse (points with their group, folders and the source's own facts),
Points (choose from what Browse found), then Check and sign.

## Added

- Shown first or under Advanced: `essential` on a package's setup field (package data). Every
  shipped package marks every field (34 setup files): what it reaches (address, endpoint, port),
  who it is (user, password, token), the certificate, and what it reads (points, topics, table,
  query) are shown first; tuning (timeouts, retries, caches, client ids, QoS, layouts, value
  pointers) folds under Advanced with its default. A package that does not say: required with no
  default is shown first. The engine settles it once (`SetupAdapter::with_essentials`) before the
  set-up choices reach a screen, so the web reads a plain yes or no.
- A refusal at its field: `DraftTest.field`. Before a test or browse starts the package, each value
  is checked against the package's own declaration; the first it refuses is named at its field
  (cause in the declaration's words) and the package is not started. A package naming the field of
  its own refusals (a wrong password) needs a change to the package protocol: not here; the form
  shows such a refusal as one notice without a field.

## Tests

- adapter-contract `every_shipped_package_marks_each_field_and_shows_at_least_one_first`,
  `an_unmarked_field_is_shown_first_only_when_a_person_must_give_it`.
- role-screen `a_value_the_package_refuses_is_named_at_its_field_and_the_package_is_not_started`
  (and the choices served with each field settled).
- web: decoders and fixtures carry `essential` and `field`; the fake front door names `host` in its
  simulated refusal.

## Proof

Affected run at 6175ca9c (base origin/main-work/test, 113 crates): fmt, clippy, architecture, web
ok; tests fail only on the collector NTFS test (fixed on main-work/collector-test-fs).

## Certificate file name (Codex: "Certificate filenames are unavailable")

The certificate upload (`SetupEdit::Certificate`) may carry `name`, the file's name as the person
picked it; it must be a plain name (no folder, no control character, at most 255 bytes) or the edit
is refused. It is kept in `DraftCertificate.name` and shown as "plant-ca.pem · CN=… · valid until …".
Test: engine-api `a_certificate_file_name_is_a_plain_name_never_a_path`.
