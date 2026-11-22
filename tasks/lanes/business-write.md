# Business writes: an openMAINT work order through approval
Status: BRIEF (write path part (c), owner via the reviewer 2026-11-22)

Branch: main-work/business-write, from main-work/write-path (it uses that lane's queue, inbox
intake and Writes screen). Never push to main.

## Goal
A person, or a rule, asks Kyubi to open a work order in openMAINT ("pump P-101 vibration high,
inspect"); a second person approves it on the Writes screen; the gateway sends it once through
a business write package, reads it back from openMAINT through the normal reader, and seals
how it ended. Same rules as device writes: never late, never twice, uncertain stays uncertain.

## What exists (library only, nothing wired)
kyubi-command: `BusinessWrite`, `BusinessWriteDriver`, `BusinessReadbackVerifier`,
`BusinessCoordinator`; kyubi-gateway: `BusinessWorker`; kyubi-business: action requests and
targets. The reader side: `native-http-json` with the openMAINT profile (cards, workflow
instances). No business write package, no pipe for one, no gateway or screen wiring.

## Build (one push each)
| Step | What |
| --- | --- |
| 1 | The business write pipe (write-process): a package that writes business records, beside the device write pipe; its declaration says which actions it offers |
| 2 | Generic HTTP JSON business write in `native-http-json`: actions as data (method, path, body from parameters, the revision guard, where the new id is); no vendor in code |
| 3 | openMAINT profile: "open a corrective work order" (`POST processes/{class}/instances`), cited from CMDBuild REST v3; read back as an instance by the existing reader |
| 4 | Gateway: business targets as data; request, approve, refuse, queue, expiry, restart as for device writes; read-back verified against the reader's record |
| 5 | Writes screen and rules: business requests shown and decided like device writes; a rule's `suggest_work_order` |
| 6 | Simulator end to end (a loopback openMAINT stand-in), tutorial, proof |

## What breaks (rule 14)
| Case | Expected |
| --- | --- |
| The record changed since it was read (revision) | refused before sending, sealed |
| An action the profile does not offer, or a hostile field | refused, sealed as refused input |
| openMAINT answers an error | rejected, with its status |
| No answer after sending | uncertain; never resent |
| The same request after a restart | the same receipt |
