# 0044: Erasing a person from sealed logs by deleting their key (crypto-shredding)

Status: proposed (design only; owner 2026-11-21, security and compliance lane; builds on
encryption at rest, encryption (removed, in git history))

## Context

Kyubi's logs are hash-chained and append-only: a record cannot be removed without breaking
the chain that proves nothing was changed. GDPR Article 17 lets a person ask to be erased.
Both must hold: the chain stays whole and verifiable, and the person's data becomes
unreadable for good.

Where a person appears today (all sealed, all by name):

| Where | What |
| --- | --- |
| Command audit (kyubi-command-contract) | requester, approver, refuser, free-text reason |
| Mapping history, `NamesConfirmed` (kyubi-context-contract, kyubi-context) | who changed or confirmed names |
| Rules (kyubi-rules-contract) | who asked for, approved or discarded a version; the Ask sentence |
| Set-up draft (engine-api `DraftChange`, `DraftSign`) | who changed or signed each part |
| Access records (front door audit) | the caller of each change |
| Settings, not logs | notification recipients (e-mail addresses), people and roles |

Machine readings, events and business records hold no person; they are out of scope.

## Decision

1. **A person ring.** Beside the site's data-key ring (encryption at rest), the site keeps a
   person ring: one random 256-bit key per person, wrapped by the master key, never written
   into a log, never exported in plain. Its file holds only wrapped keys.
2. **Personal fields are sealed under that person's key.** A field that names or quotes a
   person becomes a `PersonRef`: the person key's id, a nonce and the ciphertext of the name
   (or the person's own text), AEAD with the record's log id and field name as associated
   data. The record is then encrypted and chained as today: the chain covers the ciphertext,
   so it verifies with no key at all.
3. **A pseudonym for checks that need no name.** Each `PersonRef` also carries
   `HMAC(person key, "kyubi-person-v1")`. Checks such as "nobody approves their own request"
   compare pseudonyms; they work while the key exists and need no decryption.
4. **Erasing deletes the key.** `kyubi people erase <name>` needs a second person's approval
   (like a write). It seals a `PersonErased` record (the pseudonym, who erased, when, the
   reason; no name), then deletes the person's key from the ring and from every ring copy the
   site keeps. From then on every `PersonRef` of that person reads as "an erased person" and
   the pseudonym matches no living key. The chain, the counts and the times stay as they were.
5. **Copies.** Central copies (Nexo) hold the same ciphertext; the person ring travels to
   central wrapped for it, and the sealed `PersonErased` record makes central delete its copy
   too. Ring backups are encrypted with an epoch key that is replaced on every erasure, so an
   old backup cannot bring a deleted key back; the recovery key (first-run wizard) opens the
   current epoch only.
6. **Outputs.** By default outputs send the pseudonym, never the name. A site that sends names
   to an outside system turns that on per output; the setting is sealed, and erasure there is
   the receiving system's (said in the erase command's output, naming those outputs).
7. **Records that must keep a name.** A signature that a regulation requires to be kept
   (21 CFR Part 11 electronic records, a command's approval) has a retention basis and an end
   date. Erasing such a person is accepted and sealed at once, and the key is deleted when the
   last such retention ends ("erasure pending until 2031-03-01, required by: Part 11 signature
   retention"); the person is told the date. GDPR Article 17(3)(b) allows this; the screen
   says it plainly.

## What it touches

| Piece | Change |
| --- | --- |
| kyubi-security | person ring (create, wrap, delete, epoch backups) beside the data-key ring |
| kyubi-core | `PersonRef` field type and its encoding; reading it with or without the ring |
| Contracts naming people | `ActorId` fields become `PersonRef` in new record versions; old records read as before |
| kyubi-wal | nothing: records are already encrypted then sealed |
| Engine API, screens | a person shows by name, or "an erased person"; the erase command and its approval |
| Nexo | ring copy for central; `PersonErased` handled there |
| Outputs | pseudonym by default; names only by a sealed per-output setting |

## Consequences

- Erasure is immediate, complete and provable: the `PersonErased` record says when; the chain
  shows nothing else changed.
- Old records written before this change name people in plain inside encrypted records. They
  are erased by re-writing the log as a sealed, verified copy with `PersonRef` fields (the
  encryption lane's re-write path), then deleting the old copy; until then the erase command
  lists those logs.
- A lost person ring with no recovery key makes every name unreadable: the same rule as the
  data-key ring, and the same recovery path.
- Cost: one extra AEAD per personal field (a few per command or change, none per reading).

## Build (later, after encryption at rest)

1. Person ring in kyubi-security, with epoch backups. 2. `PersonRef` in core with known-answer
tests. 3. Command audit and mapping history first (new record versions), pseudonym checks.
4. Erase command with approval, `PersonErased`, retention bases. 5. Screens and outputs.
6. Nexo. 7. Re-writing old logs. Each with its failure tests: a deleted key never comes back
from a backup, an erased person's pseudonym matches nothing, the chain verifies before and
after, a retained signature keeps its name until its date and not a day longer.
