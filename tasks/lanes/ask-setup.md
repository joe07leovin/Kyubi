# Ask setup: choose a provider after install, attach files to a question
Status: BUILDING

Branch: main-work/ask-setup, from main (e1d4e5dc). Never push to main.
Windows, Linux and macOS equally.

## Why
After install Ask shows disabled controls and "Ask is not set up here": nothing writes the
site's `[ask]` table, and the only way to set one up is to hand-edit `site.toml`, copy a
provider file, compute its sha256 and put an API key in an environment variable. Ask also
cannot see a file the owner has (a procedure, a list of alarms).

## Covers / does not cover
Covers: an Ask setup look (provider, ready, why not) and a reviewed change on the front door
that writes `[ask]` (Claude, local CPU model, or off); the Claude key into the engine's secret
store; Settings › Ask and a link from first run; a disabled Ask that says why and links to
Settings › Ask; an attach button whose text files go with the same question.
Not here: downloading or verifying a local model (ask-local has no fetch or verify: recorded as
an owner step), PDF text (no extractor in Cargo.lock: text files only), the document store
(main-work/document-engine, not merged).

## Build on
`rules_ask::prepare` and the `[ask]` table as it is (provider files pinned by sha256, limits,
rules pack); the shipped `connectors/ask-claude` and `connectors/ask-local` provider files and
`rules-packs/default`; `kyubi_base::secrets` (store, `kyubi:` references); the reviewed-change
pattern of `front_door_schemas.rs` (digest on the view, sealed access record before the write);
`AskJobs` and the Ask panel; the kyubi-ui-design skill.

## Build (each step pushed)
1. Setup: `config/ask-setup.toml` (limits, provider defaults, upload limits; settings, not
   code). Look `ask_setup` {provider, ready, reason, key_stored}. Change
   `/v1/ask/setup/review|apply` (set-up group): Claude stores the key with the secret store and
   writes a `kyubi:` reference into a copied provider file, then pins it; Local copies
   ask-local and records the model as an owner step; Off removes `[ask]`. Other tables of
   `site.toml` are kept. The key is never returned, logged or put in an access record.
2. Screens: Settings › Ask (three choices, a write-only key field, status, review then apply);
   first run links to it after the recovery key; a disabled Ask panel says "no Ask provider is
   set up" and links to Settings › Ask.
3. Attachments (minimal, shaped for the document store): `/v1/ask/attachments` takes a
   bounded JSON upload (name, media type, text), size and type limits from settings, kept
   content-addressed by SHA-256 in one engine-owned folder (`<state>/uploads/<sha256>`), with a
   recorded entry per upload (who, when, name, digest, size, type) in that folder's index and a
   sealed access record; no filing here. An Ask question names attachment digests and their
   text is sent in the same request's context. Attach button in the Ask panel. Handover note in
   the tutorial and here: the document store takes the folder and index over by digest.
4. Tests: port tests (secret only in the store, provider change reviewed and applied, upload
   limits, disabled reason), Vitest; screenshots light and dark.

## What breaks (rules 14)
- Wrong or revoked key: the setup still applies; Ask's first answer fails with the provider's
  refusal, shown in the panel; the owner replaces the key from Settings › Ask.
- Local model not running: Ask fails to connect; the owner step says how to start it.
- `site.toml` changed between review and apply: the digest differs, apply is refused.
- Upload too large or not text: refused with the limit; nothing kept.
- Disk full: the upload is refused; Ask still works without it.

## Don't
Touch kyubi-core or the contract crates. Show, log or seal the key. A second secret store or a
second review/apply path. Download a model from the engine.

## Check
`python3 tools/affected.py`; port tests; Vitest; screenshots of Settings › Ask and the Ask
panel with attach, light and dark.

## Decisions taken as the safer option
- Local model download stays an owner step: ask-local ships no fetch or verify, and the engine
  does not fetch executables or weights on its own.
- Attachments are text only: no PDF extractor is in Cargo.lock; adding one is a dependency
  review.
- Uploads are one engine-owned, content-addressed folder with an index of entries, not an Ask
  store: the document engine (main-work/document-engine) files them and attaches them to the
  model; one upload flow for Ask, From drawings, machine pages and drag-and-drop.

## Result
