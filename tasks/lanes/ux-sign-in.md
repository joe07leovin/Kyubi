Implemented. The first paint waits for first-run detection. An authenticated handoff retains the session to retry after a transient failure, and explicitly invalid credentials return to sign-in. The timeout and retry interval come from bootstrap configuration.
Served. The 26 focused sign-in and first-run tests passed. The rebuilt fake front door passed the startup and retry layout and long-text checks.
Visually checked. docs/designs/v27/sign-in.built-{starting,retry}-{1280x720,1366x768}-{light,dark}.png.
BLOCKED main-work/ux-sign-in Inherited role-screen Clippy error prevents the required proof.
