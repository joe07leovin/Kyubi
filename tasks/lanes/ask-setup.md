# Ask setup: choose a provider after install, attach files to a question
Status: BUILT (awaiting review)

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
3. Attachments (minimal, shaped for the document store): `/v1/uploads` takes a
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

| Step | Commit | What |
|---|---|---|
| brief | c50b6be3 | this lane |
| 1, 3 | 7e95f643 | engine API (`ask_setup` look, `AskSetup` change port, `Uploads`, `AskSentence.attachments`); role-screen ports: review/apply on `site.toml`'s digest, access record sealed first, key into the secret store only, shipped provider files copied and pinned, `[ask]` rewritten with every other table kept; uploads by SHA-256 with entries; the question's documents in the request context (`RuleAsk` takes them; role-rules puts them in the slice); routes `/v1/ask/setup/review\|apply` (set-up group), `/v1/uploads` (context group); simulator; `config/ask-setup.toml` |
| 2 | 6d4581a5 | Settings › Ask, first-run link, disabled Ask says why with the link, attach in the Ask panel; tutorial 039 |
| 4 | 57fc1eb3 | attach beside the files; screenshots `ask-setup/*.png` (Settings › Ask off, Claude chosen, Claude in use, light and dark; Ask panel with a file attached, light and dark; Ask off, dark) |

| Check | Result |
|---|---|
| Port tests (kyubi-role-screen, 11 Ask tests) | Ask off says `No Ask provider is set up`; Claude without a key, a blank or two-word key, a key for Local, `other`: refused; Claude applied: key resolves through `kyubi:ask__claude`, no file under the test folder holds the key, other tables and comments as written, each provider file matches its pin, rules pack written; stale view refused; another caller cannot apply the review; Local: owner step, key removed; Off: `site.toml` back to as written; three set-up access records sealed by alice; a hand-written dotted `[ask]` is shown as `other` and refused unchanged; uploads: too large, empty, PDF, a name with a path refused with nothing written, kept by digest with one file and two entries, changed bytes never sent, two context access records; AskJobs: unknown digest refused, more than `per_question` refused, a file sent once with the question |
| Front door | 36 passed (route test: setup is set-up, upload is context, no inspect) |
| kyubi-role-rules, kyubi-engine-api (web contract) | pass; contract.json rewritten with the Ask setup and upload samples |
| Clippy (role-screen, all targets) | clean |
| Vitest | 177 passed, 4 skipped (Settings › Ask sends the key once and never shows it; disabled reason and link; attach refuses PDF and too large, sends the digest with the question; first run links to Settings › Ask; contract decode) |
| Affected run (`tools/affected.py`, base origin/main, 13 crates, head 3d7dc4b0, 539 s) | fmt, clippy, architecture ok. Tests: one failure, `kyubi-base run_kokonoe::tests::collector_delivery_follows_synced_appends...`: the WAL refuses this container's `/tmp` as unsafe storage (`filesystem: "ntfs"`); the same test fails the same way in every other lane's run here, and this lane does not touch kyubi-base's WAL. Web: unit tests, lint, types and build pass; the Cypress step cannot run because its binary download is refused by this container's network (as in core-split, first-run-polish). Both are the reviewer's laptop run. |

Decisions and design notes (kyubi-ui-design):
- The key is one-way: the review digest binds the key only by its hash, the access record never
  holds it, the reply never echoes it (`SecretText` serializes empty), and choosing Local or Off
  removes it from the store (the safer option).
- `site.toml` is edited as text (only the `[ask]` tables are replaced) and then checked: every
  other table must read the same, else nothing is written. No new TOML-editing dependency.
- The shipped provider files and rules pack are built into the screens role (like the rule
  book's pack), so a box needs no repository folder to find them; the owner can still edit and
  re-pin by hand.
- Claude means Sonnet first, Opus once on a failed check: the measured default of tutorial 030.
- Settings stays panels (not v26's side menu): the Ask panel spans both columns; a side menu is
  a layout change proposed for the owner, not built.
- The removable file chip reuses the levels chip (name and ×), not a new pattern.
- On screens other than Rules a ready Ask now says `Ask answers on the Rules screen in this
  version.` instead of `Ask is not set up here`, which would be untrue once a provider is set.
- Not here: the local model download (owner step), PDF text (no extractor), filing uploads
  (document store).

