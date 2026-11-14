# Package audit fixes
Status: BUILT (validation in progress)

Base: origin/main `9cf3ae2`. Requested findings refer to
`main-work/audit-packages` (`d4f0a4e`), `audit-findings-packages.md`.
Scope: findings 3, 6, 8, 10–15 and the MTConnect regression for finding 1.
One commit per finding; no other audit work is included.

## Results

- Finding 10: deleted the unreachable environment-gated OPC UA subscription test.
  Validation pending below; no live fixture was added or changed.

- Finding 12: OPC PLC skips only for `KYUBI_SKIP_DOCKER_TESTS=1`; `0` enables it,
  matching smoke and build_setup semantics.

- Finding 8: source qualification is explicitly ignored in plain cargo runs; both
  existing qualification drivers include ignored tests, and explicit execution
  without its fixture file now fails instead of passing without work.

- Finding 15: plant probe claims explicit loss only after its fault check actually
  observed loss; external endpoint/container reads no longer claim that proof.

- Finding 6: smoke returns 0 for all PASS, 1 for any FAIL, or distinct code 2
  for SKIP without failure. A regression test covers all three and FAIL priority.
  Current eMaint tutorial already expects real PASS (POST reads landed on main),
  so the obsolete SKIP example cited by the audit is no longer present.

- Finding 14: Linux CI now runs the three Python smoke/cleanup/build-setup suites.
  Workflow execution itself remains a GitHub CI check, not a local claim.

- Finding 13: CI and `make test-kat` use one comparison driver for all four
  independent scripts; the three existing business fixtures are unchanged, and
  the full canonical/WAL/command/source output is frozen in `kat-v1.txt`.

- Finding 11: replaced dead filters with current owner restart, ingress review,
  common form, publishing tuning and supervision tests. Each uses `cargo_exact`: it
  requires the exact name in libtest listing before execution, because `--exact`
  alone also returns success for zero tests. Existing broader checks are retained.

- Finding 3: unsupported IEC 104 ASDUs retain CASDU and object addresses; a
  selected address emits EncodeFailure loss without dropping the live link.
  Unselected objects remain ignored. Tests cover selected/unselected loss,
  reconnect, and sequential/nonsequential unknown object addresses.

## Validation and unavailable checks

Final scoped check results will be recorded here before completion.
Tutorial: nothing new to try; these repairs correct existing behavior and proof.
