# Resume a queue from sealed evidence

Think of a parcel collection receipt: Kyubi signs for a batch only after it is
safely stored. A replayable source attaches its own non-secret position token.
Kyubi seals the readings and that token together, then returns the receipt.
After a restart it reads the token from the verified log and supplies it when
opening that same connection. There is no separate bookmark to get out of sync.

From the repository in PowerShell:

```powershell
$py = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $py tools/build_setup.py -- python tools/smoke/run.py --case template-source-queue
```

This starts a disposable local queue filled with numbered items. It installs
the source through the usual review path, runs collection, cuts the connection,
hard-stops Kyubi part-way through the queue, and starts Kyubi again on the same
log. It independently reads the sealed values and checks their sequence.
It repeats at a short state path and a deep state path. No Docker or plant
connection is needed; successful temporary fixtures are removed.

Expect `Replay proof: ... readings, none missing, none twice`, followed by
`PASS template-source-queue/short` and `PASS template-source-queue/deep`.
The number collected varies with timing; items beyond the last sealed position
remain in the queue. The shared source qualification also checks read, drain,
reconnection and the package's declared version labels.

In a configured workspace, `kyubi status` shows `sealed through at ...` for a
source with a durable boundary. `kyubi read` includes its source identity and
recording time; neither view needs to print the token itself. A configured
source with no sealed boundary has no confirmed position yet.

A token that is empty, contains control characters or exceeds the package's
reviewed byte budget is refused with its cause. A batch too large for the
configured log batch budget stops collection without acknowledging that token.
Fix the configuration or package before resuming; the queue still owns the
unconfirmed items. A storage failure also prevents a receipt.

This guarantee needs a source that can replay from a position. Existing
current-value sources keep their previous behaviour: they may repeat values
across reconnects, report gaps, and never invent a replay guarantee.

A standalone connection test may inspect one replayable batch, then disconnects
without acknowledging new items. It resumes only from existing sealed evidence.
Full selected-channel readiness is checked during collection; a successful probe
does not collect data or activate a revision.
