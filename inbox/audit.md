# audit inbox

## 2026-11-25 22:16 UTC PUSHED main-work/audit-n14 428826e6652294b021474e28f5b03eb06945891e
- N14: captured connect, idle and whole-download budgets; bounded serial storage worker retains the download lease through in-flight I/O and cleanup. Signature verification still precedes the program request; fetch failure leaves the active installation unchanged.
- Five focused network/storage cases passed on the mini before queue coordination began (f9498298). The candidate adds policy validation, real CLI stalled-TLS, watchdog and injected storage-full coverage; these additions are not yet claimed green.
- queued on the mini: main-work/audit-n14. Affected fmt/Clippy/architecture/tests and tutorial execution remain pending; candidate is not BUILT.
- Open proof: an old-code negative-control execution has not run. Please provide the supported queue path for that proof; this builder will not SSH to run tests.
