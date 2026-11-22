# Health guard: watch memory, CPU, disk and lag; shed load; fail over to a warm standby
Status: IN PROGRESS, brief approved by the owner 2026-11-22 (reviewer, tasks/known-holes.md item 18; builds on R1's
engine bus, tasks/lanes/refactor-r1.md "Engine core"; nothing is built before R1 lands)

Branch: main-work/health-guard, from origin/main after R1. Never push to main.
Prompt: `Read rules.md and tasks/lanes/health-guard.md on branch main-work/health-guard, then build it.`

## Why
A box runs for years unattended. Today it reports disk space in `kyubi status` and the
operations view, and stops when the log cannot write; nothing watches memory, CPU or lag,
nothing chooses what to slow down first when the box is short, and when the box dies the
plant's records stop until a person replaces it. The owner's line: "watch memory, CPU, disk,
lag; shed load; fail over to warm standby".

## What already exists (and is reused, not copied)
| Piece | Where | Used for |
|---|---|---|
| Disk total/free/available of the log's volume, on a bounded probe thread | kyubi-fs `volume_bytes`, kyubi-base operations/storage.rs | the disk watch |
| The log refuses to write when it cannot, and alarms | kyubi-wal | the last line of defence (unchanged) |
| Declared budgets per engine (memory, CPU, named pools), held bytes reported, Degraded over budget, engines stopped in reverse order | R1 engine core (`kyubi-engine`) | the guard reads these; it adds no second registry |
| Source pacing (interval, backpressure through the outbox), the sinks' delivery pace | sources, kyubi-sink-process, delivery-adaptive | slowing without losing anything |
| Verified replica import through the source's ACKED head | `kyubi replica import`, sealed-link, Nexo | the standby's copy |
| Alarms and the one banner | alarms, front door, the screens | telling a person |

## Target
1. **The guard is an engine on the bus** (R1's contract: subscribe, state, results, answers,
   limits, life). It reads the bus's own engine reports (declared budget, held bytes, position
   behind the log head) and three probes of its own: process memory (resident bytes), CPU
   (process time per wall second), and the log volume's free bytes (the existing probe). It
   seals its findings as its own record kind (`HealthEvent`: what, measured, limit, since, what
   it did), so every action it took is in the log.
2. **Levels, as settings** (`health.toml`, no number in code, rules.md 13): for each watch an
   `attention` and a `short` level (memory bytes or percent of the box, CPU percent over a
   window, disk free bytes or percent, lag records or seconds per engine), and how long a level
   must hold before it counts (no flapping on one spike).
3. **Shedding is an order, also a setting, never a guess.** Each engine declares its class in
   its limits: `keep` (the collector run loop and the log: never shed), `essential` (rules and
   writes: slowed, never paused), `deferrable` (maths, learning, documents, generator, exports:
   paused). When a watch is `short`, the guard asks the bus to pause the deferrable engines one
   by one, lowest priority first, then to slow the essential ones (longer step interval), and
   undoes it in reverse when the watch is back below `attention` for its hold time. A paused
   engine keeps its checkpoint and catches up from the log when resumed: nothing is lost,
   nothing is computed twice. The collector is never paused; when the disk is short, the guard
   says so before the log has to stop (the log's own refusal stays the floor).
4. **Lag** is each engine's position behind the log head and each source's read lag; an engine
   whose lag keeps growing for its hold time is reported (Degraded through the bus) and, if
   deferrable, paused so it does not compete with catching up the essential ones.
5. **Warm standby (fail over).** A second box of the same site, role `standby`, keeps a
   verified copy of the primary's log (the replica import over the existing link) and its
   settings, and runs nothing that seals. It holds no lease. The primary renews a lease (a
   sealed `LeaseRenewed` every `lease_ms`, read by the standby through the link). When the
   lease is older than `takeover_ms`, the standby takes over only if it can **fence** the
   primary: the takeover is a sealed record with a fencing number one higher than the last the
   primary sealed, and every source package and write gateway accepts commands only from the
   highest fencing number it has seen. The primary that comes back reads the higher number and
   stays standby. A person can also hand over on purpose (`kyubi standby take-over`), with the
   same record.
6. **One writer, always.** If the standby cannot be sure the primary is gone (it cannot fence
   it), it does not take over: it alarms and waits for a person. Safer an outage that a person
   sees than two boxes sealing the same site.
7. Screens: the Health part of the Site screen shows each watch with its level and since when,
   what was paused or slowed and why, and the standby's state (copy behind by N records, lease
   age). One banner at most (the most severe), as the design rules say.

## Steps (one commit each, each passes `python3 tools/affected.py`)
1. This brief (owner sees it first).
2. `health.toml` and its checks (levels, holds, shedding order, standby times; every value a
   setting, refused when inconsistent: `attention` above `short`, a hold of zero).
3. The probes: resident memory and process CPU (Linux `/proc/self`, Windows process counters,
   macOS `task_info`, behind one small port; tests with a fake), plus the existing disk probe.
4. The guard engine on the bus: watches, levels with holds, `HealthEvent` record kind (new
   owner in kinds.toml, known-answer test), Look answers.
5. Shedding: pause and resume deferrable engines, slow essential ones, through the bus; undo in
   reverse; the collector never touched.
6. Lag watch per engine and per source.
7. Standby role: replica import kept current, lease records, fencing number in the source and
   write packages' contracts (new field, old packages refuse a fenced takeover rather than
   accept two writers), takeover and hand-back commands.
8. Screens: Site › Health; the banner rule.
9. Tutorial, Result, proof.

## Proof
- Unit: each level with its hold (a spike shorter than the hold does nothing; a held one acts
  once), the shedding order and its reverse, inconsistent settings refused.
- Integration: a box under a memory hog (a test engine that holds more each tick) pauses the
  deferrable engines in order, keeps sealing readings, and resumes them when the hog stops;
  each paused engine catches up exactly (its results the same as without the pause).
- Stress (tools/stress): a long run with a filling disk: the guard warns at `attention`,
  sheds at `short`, and the log never loses a record; the collector's throughput unchanged
  until the log's own floor.
- Failover: kill the primary: the standby takes over within `takeover_ms` + one lease, the
  plant's records continue with no gap the standby could have read and no record sealed twice;
  the old primary comes back and stays standby. Network split (primary alive, link down): the
  standby does not take over unless it can fence; both boxes' logs verify after.
- Integrity: every action is a sealed `HealthEvent`; the log verifies before and after.

## What breaks (rule 14; each a named test in Result)
| Case | Expected |
|---|---|
| A probe cannot measure (no /proc, permission) | that watch reports "not measured" with the reason; it never reads as healthy |
| A spike shorter than the hold | nothing is shed |
| Every deferrable engine paused and still short | essential engines slowed; still short: alarm, the collector untouched |
| An engine without a declared class | refused at registration (the bus refuses an engine without limits, R1) |
| The standby's copy is behind when the lease expires | it takes over only from its verified head, says how far behind, and the primary's tail is recovered when it is reachable (never invented) |
| Split brain (both boxes think they are primary) | impossible by fencing: a package or gateway rejects the lower number; test with both boxes alive |
| Clock jump on either box | leases use elapsed time on the box that judges them, never compared wall clocks |

## Design (decisions, the safer option)
| # | Decision |
|---|---|
| 1 | The guard is one engine on R1's bus, not a separate process: it sees the bus's budgets directly and its actions are sealed like any engine's results. A supervisor process (systemd, Kubernetes) still restarts the whole program; the guard does not replace it. |
| 2 | Shed by pausing whole engines, never by dropping records or sampling readings: the log is the product. |
| 3 | No automatic takeover without fencing (decision 6 in Target): a site prefers a visible outage over two writers. |
| 4 | The standby copies through the existing replica import and link, not a new replication path. |
| 6 | The guard runs on the one bus that exists after R1, the rules runtime's, as its governor; the collector run loop is not on the bus yet, so it is not shed (it is `keep` anyway) and its lag is not watched. When the collector moves onto the bus it is registered as `keep` and nothing else changes. |
| 7 | Health events are sealed in the guard's own log beside the rules log (`rules/health`, a derived log): two engines never share a log writer. |
| 8 | A watch this box cannot measure (CPU before its second reading; memory and CPU on Windows and macOS for now) neither sheds nor holds a shed back: only measured watches decide; the screen says "not measured" with why. |
| 5 | Kubernetes: one replica per site box stays (the chart refuses 2); a standby is a second release with role `standby`, not a second replica of the same StatefulSet. |

## Not in this lane
R1 itself; a cluster of more than two boxes per site; automatic hardware replacement;
balancing load between sites (Nexo).

## Result
| Piece | Proof | Commit |
| --- | --- | --- |
| Groundwork without the bus (`kyubi-health`): `health.toml` checked whole (levels ordered by direction, holds above 0, CPU window, shed order without keep, slow factor, takeover at least two leases); watches with levels held before they count and before they are left, not measured said at once; probes behind one port (Linux /proc, the log volume's free bytes; other systems say "not measured yet"); fencing: standby takes over only when the lease is stale and the new number is confirmed, gates refuse a lower number, a returning primary may not seal | kyubi-health 9 ok (settings contradictions refused 10 ways, hold and spike, lower-is-worse disk, not measured never healthy, Linux memory and CPU from /proc, split brain cannot write twice, a primary never heard from, elapsed time only); architecture ok | step 2 (part), 3, 7 (logic) |
| The bus learns to shed (kyubi-engine): each engine declares its class (`keep`, `essential`, `deferrable`; the rules engine is essential); the bus pauses a deferrable engine (not stepped, its position kept, it catches up when resumed), slows an essential or deferrable one (stepped every n-th time), never sheds a keep one; one governor (a keep engine named at the composition root) is asked for directives after each step; an engine may say how far behind it is | kyubi-engine 11 ok (paused then resumed catches up with nothing lost, keep never shed and essential only slowed, slowed steps every third time, only the governor is asked and only a keep engine may govern); role-rules tests, clippy ok | step 5 (bus side) |
| The guard on the bus (`HealthEngine`, a keep engine and the governor): measures memory, CPU and the log volume, moves the watches, sheds one engine per tick in the settings' order and restores in reverse, seals `HealthEvent` (what it saw and did); registered in the rules runtime with `health.toml` beside the configuration (else shipped); owners in the program | kyubi-health 13 ok (one shed per tick in order, keep never shed, undone in reverse after the hold, unmeasurable sheds nothing, an engine falling behind watched by its own lag, on a real bus: maths paused while memory is short, not stepped, resumed, and the events sealed); role-rules 38 ok (the guard on the runtime's bus, the soak still bounded); kyubi-bin, engine, rules-engine, architecture, clippy ok | steps 4, 5, 6 (on today's bus) |
| Tutorial `045-health-guard.md` (what is watched, levels and holds, classes and shedding, the standby rule) | its three commands run here: health 13, engine 11, role-rules host tests ok | step 9 (part) |
| Standby, step 1: the primary's guard seals `LeaseRenewed` (fence, holder) every `lease_ms`; a standby `Watcher` reads a copy of that log, ages leases by arrival here, and decides with the fencing rule (takeover only when fenced, else alarm) | kyubi-health 15 ok (a primary seals its lease on time; leases arriving keep the standby waiting, silence plus fencing takes over, unfenced alarms) | step 7 (part) |
| Engine API `guard` look (front door, fake, role-screen) read from the guard's sealed log: each watch's latest level, measured value and since when; what was paused or slowed, newest first, older counted. The web screen waits for release-0.3 (reviewer: no web changes until then) | role-screen `the_view_shows_each_watchs_latest_level_and_the_newest_actions`; front door 39, contract, clippy ok; affected.py Rust ok but the known collector two and an update_cli "text file busy" (6 ok on rerun) | step 8 (backend) |
| Standby, step 2: the fencing number on the write pipe (`fence` in each write frame, absent before a takeover so older packages keep working; `fencing` declared by the three write drivers, a package without it is sent nothing once the box is numbered; the package keeps the highest number in its state folder and refuses a lower one, also after a restart; a number it cannot keep refuses); the gateway's `fence_file` (missing: 0; not a number: it does not start); `kyubi standby status` / `take-over --by` (one above any number seen in the copy or here, sealed in this box's health log as its first lease, then written to the fence file) | write-process pipe (fencing cases: new primary writes, old primary refused twice across restarts, old package refused, no state folder refused); adapter-contract frame round trip; gateway fence file; role-rules `a_hand_over_takes_one_number_above_any_seen_seals_it_then_puts_it_in_force`; clippy ok; affected.py: all ok but the two known collector failures | step 7 (part) |

## Not covered yet
- Standby: no automatic takeover yet (the safer option: a person hands over); the copy is kept by
  running `kyubi replica import` (no loop on the link yet); the gateway reads its fence file at
  start (restart after a hand-over); source packages do not carry the number (they only read).
  A package's gate fences the boxes that share its state, i.e. the device side: two boxes with
  separate package folders are told apart only by the device, so a site that needs more puts the
  write package where both boxes reach it.
- Site › Health in the web (after release-0.3), the standby's state there, the one-banner rule.
- Memory and CPU on Windows and macOS (said as not measured).
- The collector's own lag (it is not on the bus yet).
