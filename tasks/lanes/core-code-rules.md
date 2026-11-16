# The core crate follows the code rules from the Rust guidelines audit
Status: BRIEF

Branch: main-work/core-code-rules, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/core-code-rules.md and build it.`

## Brief
Goal: the owner's code rules (2026-11-16, from Microsoft's Pragmatic Rust Guidelines) applied
to crates/kyubi-core, the crate every other crate depends on. No behaviour change.
Covers: crates/kyubi-core and the callers you must touch to keep the workspace building.
Does not cover: `AdapterError` (Box<dyn Error>, used by every package: a later task), other
crates' own internals, any behaviour or wire/log format.
Build on: the audit's findings for kyubi-core: about 40 public functions returning
`Result<_, String>` (adapter.rs, connection_setup.rs, adapter_versions.rs, installed_sources.rs,
fault_control.rs, context_rows.rs ...), `#[allow]` without reasons, no `# Errors` sections,
public types without Debug, the root re-exporting about 100 names that are also reachable
through `pub mod` paths.
Change:
1. Typed errors: each `Result<_, String>` in a public kyubi-core function returns a small error
   type (enum with Display and Error) that keeps any cause (`#[source]`); messages a person
   reads stay word for word, so goldens and tutorials do not change.
2. `#[allow(...)]` becomes `#[expect(..., reason = "...")]`, or goes if no longer needed.
3. Every public type implements Debug (secret-holding types keep their redacting Debug);
   every public fallible function has a `# Errors` section, panicking ones `# Panics`.
4. One public path per item: decide per item between the root re-export and the module path,
   keep one, and update callers.
5. Turn these lints on for kyubi-core only, so it stays clean: missing_debug_implementations,
   clippy::allow_attributes_without_reason, clippy::missing_errors_doc,
   clippy::missing_panics_doc.
What breaks:
- behaviour: every existing test passes unchanged except where a test matched on a String
  error, which now matches the typed error; say each such change in Result.
- hostile/load/month: not applicable (no behaviour change); say so.
Don't: change what any function does, any message text a person sees, the log or wire format,
or AdapterError.
Check: python tools/build_setup.py -- cargo fmt --check; clippy -D warnings for the whole
workspace; `cargo test --workspace` (name every test your storage refuses; kyubi-core's own
tests do no file work and must all run).

## Result
