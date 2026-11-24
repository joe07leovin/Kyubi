Implemented. Rebased the UI stack on relationship-remove and merged collector-test-fs. The review fixes restore a filled Overview action, unmount the closed Ask frame while preserving its draft, and explain when a setup comparison is not available.
Served. Rebuilt the fake front door. All 32 design-system Cypress cases passed, and the Overview panel and Kept captures passed layout and long-text checks.
Visually checked. Reviewed Overview with Ask in light and Notifications in dark. Captures are in target/ux-review-final-captures/site-overview-*.png and kept-visualisers.built-*.png.
BLOCKED main-work/ux-rebase Model timing and native recovery and Postgres conformance checks failed.
