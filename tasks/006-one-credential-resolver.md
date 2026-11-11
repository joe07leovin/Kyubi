# 006 — Every secret is a reference resolved through one resolver
Status: DONE

## Brief
Goal: WANT.md Next #2. Config holds only references (`env:NAME`); every secret is resolved
through `kyubi_core::credentials::CredentialProvider`; a cloud identity provider can be added
later by registering it, with no caller change. ADR 0039 rules still apply (no secret in argv,
child env, logs, review output or persisted config; zeroized transient values).
Today four paths bypass the provider: Kokonoe MQTT login (kyubi-bin/src/kokonoe_config.rs
SecretSource env/file), gateway broker password (kyubi-gateway/src/runtime.rs:108 password_env),
business ingress token (run_business.rs token_env), OPC UA package login
(kyubi-connectors/src/opcua/session.rs:863 PasswordSource env/file).

Change:
1. kyubi-security: one `Resolver` implementing `CredentialProvider` that dispatches by the
   reference scheme to registered providers; `env:` is the only one registered. Unknown scheme,
   empty name, or a value with no scheme (plain text) is refused at config load.
2. entry.rs (composition root) builds the Resolver and injects it; no other code calls
   `std::env::var` for a secret or knows a scheme.
3. Kokonoe, gateway and business ingress take `username`/`password`/`token` = reference fields
   (drop `*_env`/`*_file`; dev phase, no aliases) and resolve through the injected provider.
4. OPC UA package: username/password become declared credential fields delivered in the
   source-v2 open frame (ADR 0039); delete PasswordSource env/file. X.509 key files stay
   certificates (0039 #6), out of scope.
5. Update examples, docs, config/ and CI fixtures to the reference shape (not tools/local-demo.ps1
   or data/).
6. Tests: a fixture provider registered under a test scheme is used by all four callers with no
   caller change (proves pluggability); plain-text value refused; error text names the reference,
   never the value.

Don't: add vault/keychain/file/cloud providers; change certificates, WAL, seal order or write
behaviour; touch the UI. Add no checks this Brief does not list. Don't stop at a partial slice.

Check (rules.md env vars):
- `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`
- `git grep -n -E "password_env|token_env|username_env|password_file|PasswordSource" -- crates config` empty
- `git grep -n "env::var" -- crates/*/src` lists no secret lookup outside kyubi-security

## Result
Commit: `task-006-one-credential-resolver` (stable Git tag for this single task commit).
Changed: one registered Resolver, env-only production registration in composition, injected CredentialProvider; unknown/empty/plain references refused during admission and source candidate review without lookup.
Changed: Kokonoe/gateway username/password and ingress token reference fields; retired secret-file and environment-name aliases; typed zeroizing broker credentials and reference-only errors.
Changed: native package declares username/password and receives private source-v4 Open (the current credential-aware contract); no adapter secret lookup; private input/read-ahead buffers and values clear on drop. Certificates/WAL/write policy unchanged.
Changed: maintained examples, documentation, demo generators and fixtures use reference shapes; protected tools/local-demo.ps1, user state and credentials untouched.
Checks: cargo fmt --check PASS; cargo clippy --workspace --all-targets -- -D warnings PASS (TEMP/kyubi-006-{fmt,clippy-final}.log).
Checks: cargo test --workspace PASS: 1524 passed, 0 failed, 5 ignored/not run; KYUBI_SKIP_DOCKER_TESTS=1 (TEMP/kyubi-006-tests-final.log).
Checks: retired-field git grep empty; env::var scan audited with explicit recursive src glob: only kyubi-security resolves Rust host secrets (TEMP/kyubi-006-{retired-fields,env-scan}.log).
Evidence: shared registered test-scheme provider used by all four callers; CLI rejects unknown/empty/plain references while supported missing values can be reviewed; private-frame version/redaction, byte bounds, audit and durability tests PASS.
Problems: native authentication is covered by snapshot/private-frame fixtures; live secured PLC authentication and non-Windows gates were not run. No cloud/file/vault providers added.

## Review
Review of c490670 (tag task-006-one-credential-resolver):
Verdict: DONE
All Checks pass: fmt, workspace clippy -D warnings, workspace tests 146 suites / 1524 passed /
0 failed / 5 ignored; retired-field grep empty; remaining `env::var` in crates/*/src are
NO_COLOR/USER/package invocation scope, only kyubi-security reads a secret. One `Resolver`
(scheme → registered provider, env only) is built in entry.rs / gateway main.rs and injected into
Kokonoe, gateway, ingress and the package host; all four resolve through the `test:` fixture with
no caller change; plain text / empty / unknown scheme refused at load; errors name the reference.
OPC UA login arrives only in the private source-v4 Open (the ADR's "source-v2" by its current
name). SecretValue is zeroizing end to end (mqtt Credentials, private frame buffer).
