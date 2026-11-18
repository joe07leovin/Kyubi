# Stress findings: restart CPU spike and DNP3 order after a kill
Status: BRIEF (owner 2026-11-18)

Branch: main-work/stress-findings, from main. Never push to main.
Prompt: `Read rules.md and tasks/lanes/stress-findings.md on branch main-work/stress-findings, then fix them.`

## Brief
Goal: the stress cases on main pass. Today every one fails on the first fault and the DNP3
cases also on the second (tasks/known-holes.md, "Found by the stress cases merged
2026-11-18"). Nothing is lost silently in any run; these are the remaining failures.

1. Restart CPU spike (hole 39). Right after each owned kill and restart, the collector is
   sampled at 230-283 % CPU against the declared 200 % budget (median ~19 %), and "fresh
   channels were not observed within the restart readiness budget". Seen in every stress case
   (OPC UA plant-scale-20000-server, MELSEC, DNP3, template). Find what the collector does in
   its first seconds after start (log reopen and verify, catch-up delivery, source process
   start, channel re-registration, status writes) with measurements per step, name the step
   that spikes, and make start-up bounded and paced from existing policy (no new hard-coded
   numbers). Readiness: fresh channels within the budget after a restart.
2. DNP3 order after a kill. An event the outstation sent just before a kill, not yet sealed,
   is re-sent after the class 0 snapshot Kyubi reads on reconnect, so per point the
   destination gets the newer static value before the older timed event (8 per kill that
   lands between send and seal; e.g. dnp3-store-forward sealed seq 697-700 after 541-544).
   Fix the order at the source (for example: read pending events before the integrity
   snapshot on reconnect, or seal by the event's own time and order) so per point nothing is
   delivered older-after-newer, with a test that fails before the fix.

Don't: raise the CPU or readiness budgets; change the stress tool's counting; hide a
measurement; retry or lengthen a timeout as a fix (races are faults).
What breaks (tests): restart under load with 20,000 points; repeated kills; a kill between
DNP3 send and seal; each fix has a test that fails on main first.
Check: fmt; clippy -D warnings; the affected crates' tests; the stress cases short:
plant-scale-20000-server needs Docker (say if your sandbox cannot run it; the reviewer runs it
on the laptop), dnp3-store-forward, dnp3-scale, melsec-store-forward, template-store-forward.
Numbers before and after in Result (CPU samples, readiness time, out-of-order count).

## Result
