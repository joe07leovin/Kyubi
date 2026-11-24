# Choose who answers Ask, and send a file with a question

After install Ask is off: nobody answers it yet. The Ask panel says so (`No Ask provider is set
up.`) and links to **Settings › Ask**, where you choose:

- **Claude**: Anthropic's model over the internet. Paste an API key once; it goes into this
  box's secret store, is never shown again and is never written to a log or a settings file.
  The question and the matching part of the model leave the box.
- **A model on this computer**: a local chat server, CPU only. Nothing leaves the box. Kyubi
  does not download the model: getting it and starting the server is yours to do (the page
  says how).
- **Off**: Ask does not answer.

The first-run wizard links to the same page from its last step (`Choose in Settings › Ask`).

Choosing is one reviewed change, like a set-up edit: the page reads the site settings, you
choose, the engine checks the choice on the settings it was made on, seals your access record,
then writes. If `site.toml` changed in between, nothing is written and the page says so.

## Try it

From the repository root, build the screens and start the simulated front door (no real
engine; the simulator keeps no key, only that one was given):

```sh
npm --prefix web ci && npm --prefix web run build
KYUBI_FRONT_DOOR_TOKEN=try-it-token-1234567890 cargo run -q -p kyubi-front-door --features test-support --example front_door 127.0.0.1:9471
```

Open `http://127.0.0.1:9471/#/settings?section=ask` and sign in with
`try-it-token-1234567890`, then:

1. **Ask** says `No Ask provider is set up`; **Off** is marked `In use here`; **Use this** is
   not available until you choose something else.
2. Choose **Claude**. The **Claude API key** field appears (a password field). Type any key,
   click **Use this**: `Ask answers.`, **Claude** is marked `Key stored`, and the field is empty
   again: `A key is stored. Leave empty to keep it.`
3. Open **Rules**, then **Ask** in the top bar. Click **Attach a file** and pick a `.txt`, `.csv`
   or `.md` file of at most 32 KB: it shows under the panel with a `×` to remove it. A PDF or a
   larger file is refused with the reason and not sent. The file goes with the next sentence
   you draft.
4. Back in **Settings › Ask**, choose **Off** and **Use this**: the Ask panel says why it cannot
   answer again, with the link.

## On a real box

What **Use this** writes, beside your configuration:

- `site.toml`: its `[ask]` table only (every other table and comment stays as written). For
  Claude: `provider = "claude-sonnet"`, `fallback = "claude"` (the measured default: Sonnet at
  low effort first, Opus once when its answer fails the check), the limits from
  `ask-setup.toml`, and each provider file pinned by its SHA-256. For the local model:
  `provider = "local"` on `127.0.0.1:8080`. Off removes `[ask]`.
- `ask/claude-sonnet.toml`, `ask/claude.toml` or `ask/local.toml`: the shipped provider files
  (`connectors/ask-*`). The Claude files name the key by reference, `kyubi:ask__claude`, never
  the key; `ask/pack.json` is the shipped rules pack.
- The key: in the state folder's secret store (encrypted). Choosing the local model or Off
  removes it.

An `[ask]` you wrote by hand in another way (dotted keys, an inline table) is shown as
`Set up by hand in site.toml` and is not changed from the page: edit it by hand, or remove it
and choose again.

For the local model, start the server yourself, CPU only:

```sh
llama-server -m <model.gguf> -ngl 0 --port 8080
```

Get the GGUF model from a publisher you trust and check its SHA-256 against theirs; Kyubi
fetches no model and runs no download.

## Files sent with a question

An attached file is kept by the engine before it is sent: its bytes under their SHA-256 in the
state folder's `documents/<sha256>.kyd`, encrypted with the site's data keys (once, however often
it is sent), with an owner-only entry per upload
(who, when, name, media type, size) in `uploads/<sha256>.json` under that state folder. Each upload's access record is sealed
first. The draft request carries the files' text as `documents` in its context, as data, never
as instructions; the request's `request_bytes` still bounds it.

Attachments require usable site data keys; missing or damaged keys refuse the upload.
Text attachments support `text/plain`, `text/csv` and `text/markdown`. The document worker
also adopts these encrypted attachments by digest. Drawings and manuals use the document
upload flow described in [plant documents](040-plant-documents.md).

## Settings

`config/ask-setup.toml` (copy beside your configuration as `ask-setup.toml` to change it):
`folder`, `key_name`, `key_bytes`, `site_bytes`, `local_step`, `[limits]` (written as
`[ask.limits]`, see [030](030-draft-a-rule.md)), and `[uploads]`: `max_bytes` (below the front
door's `body_bytes`), `media_types`, `per_question`, `max_files`, `name_chars`, `entries`.

## What goes wrong

- **Ask fails with the provider's refusal after choosing Claude.** The key is wrong or revoked:
  paste the right one in **Settings › Ask**.
- **Ask cannot connect with the local model.** The local server is not running on port 8080.
- **`The site settings changed since this page read them...`** Someone else changed
  `site.toml`; the page reads it again, choose again.
- **An attachment is refused as too large or full.** `max_bytes` in `ask-setup.toml` bounds
  one attachment; `max_files` counts distinct attachment digests, including retained upload
  entries. Adoption by the document worker does not clear that quota.

## Two processes opening the secret store

The store has one cabinet key, shared by every process that opens it. First use now takes
an exclusive local lease before creating that key and checks again after taking the lease.
A competing initializer refuses with `WouldBlock` until the winner finishes; reopening then
uses the winning key. Reading an existing store never creates a key or changes permissions.
Damaged key bytes, or a missing key beside retained encrypted secrets, refuse without replacement.
Restore the complete verified store backup; generating a new key cannot open the old values.

Try the disposable process fixtures:

```text
cargo test -p kyubi-security --lib secret_store
```

Expect both processes' different secrets to decrypt after reopening. The fixture also kills
its own initializer before publication: a partial temporary file is preserved and never
treated as a key. Windows exercises a real key-read sharing denial; Unix checks private modes.
No existing credentials or production directory are used.
