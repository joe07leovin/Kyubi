# Build lanes share one network test budget

The build host is like a car park: two lanes may prepare work together, but opening
all their test connections at once can use every local port. Compilation still
runs in parallel. Network-capable checks wait for one shared OS file lease, across
checkout folders; a second lane never starts those checks while the first holds it.

With the configured Python 3.11+ on any build host, from the checkout root, try the
disposable process controls:

```sh
python -m unittest tools.tests.test_test_resources
```

Expect zero failures and the negative-control message showing that the actual old
driver admits concurrent network phases. The controls start two real processes in
different working folders, prove waiting versus entry, allow compilation beside a
held test lease, and prove failure/cancellation/owner termination releases admission.
They use temporary files, no compiler, production account, plant or external server.

The normal build gate uses this automatically. Settings are in
`tools/build-budget.toml`, under `test_resources`: a host-wide absolute `lock_file`
(`~` expands to the build user's home), admission `wait_seconds`, `poll_seconds`,
and `parallel_steps`. Keep every checkout of both runner lanes on this gate version
and on the same lock path before qualifying concurrent operation. Existing older
gates do not participate in its lease; this change cannot control an unpatched lane.

A waiting lane prints `Waiting for shared network-test lease` once. It resumes after
release. An expired admission budget, missing/invalid policy or inaccessible lease
refuses the phase without running or retrying its command. Do not remove the lock
file to unblock a lane: the OS releases the lock when its owner exits, and replacing
its file could admit two owners. Commands that fail still fail; no retry is added.

The webhook's fifty fresh child-process rounds, encryption comparison, value and
evidence assertions remain unchanged. They run on the mini through the normal gate;
this process-control tutorial alone is not a passing webhook or cross-platform
runtime receipt. The reported client-side EADDRNOTAVAIL and existing shared listener
rule out assuming one new listener per round; live TIME_WAIT counts were not captured.
