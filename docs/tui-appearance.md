# Terminal appearance and operational evidence

The shared visual contract covers Configure, Operate, Inspect, Business, Model
and Ontology. Colors indicate domains; labelled severity and freshness remain
separate. Ingress is cyan, egress violet, writes amber, reads green and ontology
pink. Only the keyboard-owning panel is outlined. Reviews use compact cards;
long evidence remains scrollable. Ordinary selected rows highlight their full width.

Use `?` in a workspace to open contextual help, then type to search its actions.
Esc closes help and restores the workspace. It does not save or discard a draft.
While entering text in a form/filter, keys remain input rather than opening help.
Short hints use the same action descriptions as searchable help. Unicode/ASCII
and NO_COLOR modes keep labels and focus; Nerd Fonts are not required.

## Appearance settings

In F1 press Shift+P, choose **Kyubi appearance**, edit the declared fields,
press Enter to check, Ctrl+R to review, then `y` to save. Esc from review keeps
editing. **Reopen Kyubi** to activate appearance changes. No collector restart,
collection revision, device permission or certificate trust is implied.

The equivalent file workflow uses the same component owner and review action:

```powershell
kyubi workspace settings export --owner kyubi-appearance --out appearance-candidate.toml
# Edit the exported candidate, retaining its schema and expected revision.
kyubi workspace settings apply appearance-candidate.toml
# Review the changes, then repeat with --confirm and the printed review digest.
```

The workspace's `tui.toml`, beside `channels.toml`, remains the authority. The
candidate file is not a live override. An absent authority uses the bundled
appearance asset; an invalid/unreadable existing file reports an error. Existing
branding and domain colors survive loading legacy files without semantic tokens.
RGB channels range from 0 to 255; semantic colors also accept the declared
terminal color names. Branding must be single-line text without controls.
An empty logo hides it; `logo_min_width` is terminal columns.

Reviews bind the exact candidate, opening file state and declared validation
schema. Cooperating writers use the existing file lease; stale updates are refused.
Unmanaged editors do not honor that lease, so simultaneous direct file replacement
is not guaranteed transactional CAS. Use the candidate workflow for reviewed edits.
A leftover `tui.toml.pending` is retained recovery evidence and is never overwritten.
A reported sync failure after replacement is uncertain: reread before retrying.

```mermaid
flowchart LR
    FILE["Workspace tui.toml authority"] --> OPEN["Validated captured appearance"]
    FORM["F1 component form"] --> REVIEW["Shared candidate validation and exact review"]
    CANDIDATE["CLI settings candidate"] --> REVIEW
    REVIEW -->|"explicit confirmation; lease and baseline recheck"| FILE
    OPEN -->|"terminal reopen"| UI["Shared theme across six workspaces"]
    STATUS["Bounded observed status and separate storage sample time"] --> UI
```

## What Operate measurements mean

The app bar describes the **last sampled** collector phase and sample freshness;
it is not a PID probe or authorization verdict. Static signal values do not imply
a broken source. Missing/stale observations never become healthy zero values.

Disk utilization is used bytes divided by the capacity reported for the configured
raw-WAL filesystem. Caller-available space is shown separately from filesystem free
space. Platform APIs and account quotas can limit capacity reporting; inconsistent
or unsupported measurements are unavailable, not replaced with the system drive.

**WAL share of volume** uses logical durable segment lengths divided by that
volume's reported capacity. It is not allocated physical blocks, a retention quota,
the entire workspace size or payload bytes counted in the current process.
Storage measurements have their own timestamp; a fresh status cache cannot make
an old storage observation fresh. A blocked probe does not block ingestion or input.

Publisher backlog is raw records. Its bar is scaled against the largest observed
publisher backlog, not a capacity percentage. PUBACK duration is correlated
acknowledgement timing, not end-to-end delivery lag. Unmeasured read/command rates
stay unavailable; chart gaps are missing evidence, never fabricated zero traffic.

Implementation and qualification evidence belongs to
[PASS-009](stories/2026-11-08-009-tui-visual-contract.md) and
[ADR 0035](adr/0035-tui-appearance-and-storage-observations.md).
