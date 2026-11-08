# ADR 0027: One terminal application

> **Current reading (2026-11-08):** Current shell has F1 Configure, F2 Operate, F3 Inspect, F4
> Business, F5 Model and F6 Ontology. 0028/0030 extend the original three-tab record; controls
> do not imply completed business mutations.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Unified Configure/Operate shell implemented; Inspect implemented in ADR 0028.
- **Date:** 2026-11-04

`kyubi open` is the TUI entry point. F1 Configure, F2 Operate and F3 Inspect
are application workspace switches; Tab keeps its existing panel meaning.
The separate top-level `operate` command is removed. `status`, `read` and `verify`
remain useful noninteractive CLI tools.

The shell constructs controllers once. Switching preserves Configure edit buffers,
selection, pending forms, unsaved drafts and background discovery. Discovery is
polled while hidden. Global exit from a read-only workspace routes through the
existing Configure save/discard guard. A pending Configure dialog must be finished
or cancelled before exit; a tab switch never applies or saves it implicitly.

The composition root injects WorkspaceIo and StatusRead independently. No new
protocol, filesystem or storage dependency enters the TUI. Status reads stay on
its bounded background worker; slow reads cannot block terminal input. Shared
Theme and existing Configure/Operate rendering remain authoritative. F3 now consumes the separate read-only evidence port (ADR 0028).

Tests cover persistent pending text and the dirty-exit guard across workspace
switches. Existing review/Configure and Operate tests remain applicable. No native
session is opened by switching to Operate, and quitting never stops the collector.
