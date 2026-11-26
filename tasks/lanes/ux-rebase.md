Implemented. Rebased the UI stack on relationship-remove and merged collector-test-fs. The review fixes restore a filled Overview action, unmount the closed Ask frame while preserving its draft, and explain when a setup comparison is not available.
Served. Rebuilt the fake front door. All 32 design-system Cypress cases passed, and the Overview panel and Kept captures passed layout and long-text checks.
Visually checked. Reviewed Overview with Ask in light and Notifications in dark. Captures are in target/ux-review-final-captures/site-overview-*.png and kept-visualisers.built-*.png.

Implemented for review 2. Wait for the shared panel to settle, pad machine search with the panel body, separate setup test text, truncate the input address, and space the connection settings by 4 px. The fake machine detail now follows the list's confirmed state.
Served. Rebuilt the fake front door and captured both themes at 1280×720 and 1366×768. Site In and Site readings have zero long-text findings.
Visually checked. See docs/designs/v27/site-overview-notifications.built-*.png, catalogue-reach.built-*.png, machine.built-*.png, sign-review.built-*.png, setup-{4,5,6,second-reader}.built-*.png and docs/designs/site-readings.built-*.png.

BLOCKED main-work/ux-rebase Model timing and native recovery and Postgres conformance checks failed.
