# PASS-2026-11-08-001 — Require a story and checklist before each pass

Status: Verified; private delivery is the containing commit after its push is confirmed

## Story and scope

As the project owner, I need every development pass to start with a bounded story
and strict, observable acceptance criteria, so work does not expand into repeated
refactoring, broad test runs or unsupported completion claims.

Request: create the agent's per-pass checklist and a dedicated story folder.
Parent requirements: [engineering rules](../../rules.md) and the user's current
instruction. This is workflow documentation, not a runtime implementation pass.

Checkout before editing: main, HEAD ae3ee1778edfa9afddd9e1ed9fefe5b91a448eba,
origin ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git. Preserve the existing
settings.rs residue and tools/local-demo.ps1. The user-supplied untracked
development-checklist.md is explicitly included in this request.

In scope: this story, a reusable story template, folder instructions, the common
development checklist, and targeted AGENTS.md/rules.md links and workflow wording.
Out of scope: runtime changes, new services, test frameworks, CI enforcement,
configuration cleanup, adapters, patent notes and roadmap implementation.

## Ownership, variation and risk

These are repository-level developer instructions, independent of protocol,
vendor, language, UI, OS, storage or deployment. Reuse rules.md as policy authority;
stories record one pass's execution contract and link the existing full roadmap
acceptance. No parallel milestone backlog or weaker completion contract.

Risks: contradictory instructions, duplicated policy, automatic over-testing,
story scope silently shrinking, and implying that Markdown is executable enforcement.
No WAL, credentials, settings authority, supported data or runtime behavior changes.

## Acceptance criteria fixed before implementation

| ID | Given / when / then | Verification and required evidence | Result |
|---|---|---|---|
| AC01 | Given a new pass, when instructions are read, then AGENTS.md/rules.md require reading the checklist and creating a Ready story before implementation edits. | Inspect both entry points and their links. | VERIFIED |
| AC02 | Given a story, then it identifies outcome, baseline evidence, scope/non-goals, parent acceptance, ownership, reuse/variation, risks and observable numbered criteria. | Inspect the reusable template and this example. | VERIFIED |
| AC03 | Given an acceptance item, then its normal workflow, test/evidence and result are recorded; missing evidence blocks closure. | Template includes traceability, status vocabulary and closure gates. | VERIFIED |
| AC04 | Given existing project requirements, then stories link and preserve the complete parent contract rather than silently narrowing it or adding another roadmap. | Inspect folder guidance and rules change. | VERIFIED |
| AC05 | Given a scoped change, then tests begin focused, expansion has a reason, platform gates can be scoped, and full-workspace/ignored tests still require explicit authorization. | Inspect checklist ladder and pinned/logged execution requirements. | VERIFIED |
| AC06 | Given architecture checks, then shared infrastructure is not forced into core, existing materially different consumers count, and tunables/safety/TUI obligations remain mandatory where applicable. | Compare checklist wording with rules.md. | VERIFIED |
| AC07 | Given an already authorized task, then a Ready story does not introduce routine user approval; scope changes are documented and unfinished criteria stay visible. | Inspect story lifecycle and change-control guidance. | VERIFIED |
| AC08 | Given the completed documentation pass, then only its files are committed/pushed privately after local link, template and whitespace checks. No runtime gate is presented as necessary or executed. | Validation log/commit/delivery evidence; unrelated files preserved. | VERIFIED |

## Smallest sufficient verification gate

Documentation only: check local links, mandatory template sections, AC/result
coverage, consistent instruction wording, Git whitespace and staged file scope.
Rust fmt/Clippy/tests, Docker, hardware and runtime UI gates are not applicable
because this pass changes no executable code, data format, configuration or UI.

## Scope changes

None. The new folder is explicitly requested; the prior prohibition on a new
parallel tracker is reconciled by making stories linked pass records, not a
replacement milestone backlog.

## Closure evidence

Contract recorded before implementation edits. Local validation checked all six
files as UTF-8, local Markdown links, mandatory template sections, eight AC rows,
AGENTS/rules entry links, scoped-gate requirements and whitespace. No Cargo/Docker
or runtime tests were run: documentation only.

| rules.md gate | Result and evidence |
|---|---|
| Scope/ownership | PASS: main/private origin/baseline verified; only the six named workflow documents are included. |
| Agnosticism/coupling | PASS: neutral instructions; core ports distinguished from shared infrastructure. |
| Configuration | NOT APPLICABLE to runtime: no settings/default/authority changes; full acceptance preserved in checklist/template. |
| Adapter extensibility | NOT APPLICABLE to runtime: no adapter/host code; parent contract cannot be waived by a story. |
| Reuse | PASS: rules.md remains authority; reusable checklist/template link existing roadmap acceptance; no tracking service. |
| Operator/TUI | NOT APPLICABLE to runtime: developer documentation only; no operator screen/action changes. |
| Safety/compatibility | PASS: no code/data/WAL changes; no historical story fabricated; user files preserved. |
| Security/resources | PASS: no credentials, runtime processes, services or resource-policy changes. |
| Verification | PASS: document structure, local links, AC coverage and whitespace/scope gates; runtime checks excluded. |
| Documentation/delivery | PASS for documentation; delivery is confirmed by the containing commit and successful private push at closure. |

Delivery reference: use `git log -- docs/stories/2026-11-08-001-pass-contract.md`
to identify the containing commit; confirm it is on the verified private origin.
The final report supplies the actual hash. If push fails, status is Delivery
pending rather than Done. No separate self-referential commit is needed.
