# Known holes

One page. Every hole we know of, worst first. Marks: FIXED, DOING, WAITING.
Kyubi works on a good day; this list is what we do not yet know or handle on a bad day.
Nothing new is built until the top five are FIXED.

| # | Hole, in plain words | Mark | Where it gets fixed |
|---|---|---|---|
| 1 | No tool to test load, long runs, outages and kills. Without it nothing can be called done. | WAITING | stress tool, next task |
| 2 | Store and forward is proven only on a tiny fake outage, not on a real server stopped for minutes or hours. | WAITING | stress tool |
| 2b | Many sources and many destinations at once have never been run under load: does one flooding source or one dead destination hurt the others? | WAITING | stress tool, second stage |
| 3 | On a real Kafka broker the "sent up to here" bookmark stalled. Cause: the broker lacked the context topic and Kafka never confirms a record for a topic that is not there. Now checked first, fails at once with a plain cause. Real broker: short and deep runs pass (2026-11-15). | FIXED | merged |
| 4 | One reading a destination refuses for good blocks that destination forever. Decided: set aside, alarm, stop after a limit. | WAITING | cloud builder |
| 5 | The sealed log is never trimmed or compressed. The disk fills, then reading stops. | WAITING | design first, then a task |
| 6 | Nothing stops a setting that asks a machine controller for data far too often. | WAITING | cloud builder |
| 7 | Values are put into database commands as text. No test tries a hostile value. | WAITING | cloud builder |
| 8 | Tests failed when the laptop was busy. Four causes found and fixed, each 50 of 50 under load; one was a real decode fault, not timing. Five loose ends sent back. | DOING | laptop builder, 025 REDO |
| 9 | One garbled reply and a machine is never read again until a restart by hand. | WAITING | cloud builder |
| 10 | A command with no clear answer locks its target with no time limit. | WAITING | cloud builder |
| 11 | Many tests skip themselves silently when one setting is missing; a green run may prove less than it looks. | WAITING | reviewer checks |
| 12 | No scan of the libraries we use for known holes, and no scan for passwords in the repository. Built 2026-11-15 on a branch: no real password in the history; the library scan is red, see 30 to 32. | DOING | cloud branch, waits for the reviewer |
| 13 | Context tables have kinds and fields fixed in code. | WAITING | laptop builder, after the stress tool |
| 14 | One device type can silently lose a kind of reading it does not understand (IEC 104). | WAITING | a fix exists, unchecked |
| 15 | About 12 finished branches wait for the reviewer's check on the laptop. | DOING | reviewer |
| 29 | After a restart with readings still to send, the MQTT own-names destination published the newest reading first, then the older ones, then the newest again (real broker, deep run, 2026-11-15: 375, 414, 376 ... 413, 414 on one state topic). A reader of that topic sees time run backwards. Nothing was lost. Evidence: C:/Users/User/Documents/ChatGPT/review-logs/kafka-position/own-names-fail. | WAITING | destination host job, then the stress tool must catch it |
| 30 | The OPC UA library is under the MPL-2.0 licence; our rule allows permissive licences only. Commercial use is allowed, changes to its own files must be published. Owner decides: a named exception, or replace the library. | WAITING | owner |
| 31 | Known weakness in the RSA library used when Kyubi creates certificates (RUSTSEC-2023-0071). The fixed version needs the certificate code changed. | WAITING | own job |
| 32 | Five known weaknesses in certificate checking inside the MQTT client library, still present in its newest release. Affects MQTT over encrypted links. Needs a replacement or a patched client, then the broker cases again. | WAITING | own job |
| 33 | A source that is told how far the log is sealed gets one extra record per reading, so its log grows twice as fast as its data (seen with DNP3: 29,049 readings, 29,049 receipts in three minutes). | WAITING | with 5, log size |
| 34 | Reading the log while Kyubi is writing fast is very slow: 40,000 records took over two minutes with a source sealing 300 records a second, and 6 seconds for 58,000 when nothing was writing. Found through the DNP3 smoke case, which fails or passes on timing. A person looking at a busy site would wait minutes. | DOING | laptop builder, 025 fix 6 |
| 35 | Some settings and descriptions with numbers in them are refused when all of Kyubi is built together, and accepted when a piece is built alone (setup descriptors, gateway configuration). The same cause as the discovery fault fixed in task 025, in more places. Found 2026-11-15 by running every test in one go. | DOING | laptop builder, 025 fix 7 |
| 16 | Rules, cloud copy and multi-site are not built yet; their bad-day behaviour is undefined. | WAITING | later, with those features |

## From the design review (2026-11-14, read of the code; the stress tool must confirm each)

| # | Hole, in plain words | Mark | Where it gets fixed |
|---|---|---|---|
| 17 | A damaged or unreadable bookmark makes a destination resend the whole log from the first reading. Databases cope; Kafka and MQTT get everything twice. | WAITING | design first |
| 18 | A slow destination can get stuck for good: a batch that cannot finish inside the time limit is retried at the same size forever. | WAITING | with 4 and 19 |
| 19 | After an outage every destination retries at a fixed pace and then catches up at full speed, all at once, onto a server that has just come back. No growing waits, no pacing. | WAITING | with 4 |
| 20 | A destination whose task ends on an error stays dead until Kyubi is restarted. Only a log line says so. | WAITING | design first |
| 21 | On Windows only Ctrl+C stops Kyubi cleanly. There is no service: nothing restarts it if it dies, and a service stop is a hard kill. | WAITING | design first |
| 22 | InfluxDB and SQL destinations send one reading per round trip. Speed is capped by the network, far below what the log can deliver. | WAITING | after the stress tool measures it |
| 23 | Start-up checks the whole log twice. With no trimming, restart time grows with age. | WAITING | with 5 |
| 24 | One chatty source can fill the shared queue and make every other source wait. | WAITING | stress tool stage 2 proves it first |
| 25 | A reading's identity does not include the site. The same device name at two sites gives the same identity. Blocks multi-site. | WAITING | before cloud and multi-site |
| 26 | The monitoring endpoint promised in WANT is not built. Lag per destination is only in a file. Package error output is thrown away. | WAITING | own task |
| 27 | Packages run with the user's full rights, no sandbox. The push source and the HTTP destination accept a token over plain HTTP. | WAITING | security task |
| 28 | Every file format accepts exactly one version. No way to read an older or newer log. Fine in development, not for a pilot. | WAITING | before the pilot |

Strong, keep as is during refactoring: one sync per batch in the log and stop-on-damage;
a bookmark per destination saved only after exact confirmation; pull-based, bounded intake;
configuration reload that is checked, recorded and keeps the old one on refusal.

## Decided 2026-11-14: the front door is the organising work

Owner: do it properly. Order: (1) the jobs in progress, (2) stress tool stage one as the
safety net, (3) engine out of the command-line program, (4) Kyubi as a service, (5) the
front door for CLI, web and cloud. Folded into it instead of being separate jobs: holes 20,
21, 23, 26, 27 and refactors R1, R2, R3, R5. Each step is shown as a design before code.

Step 5, first half, merged 2026-11-15: the door and its contract with the engine exist as two
crates (kyubi-engine-api, kyubi-front-door), tested against a pretend engine only. Checked on
the laptop: 22 tests, the tutorial step by step, hostile requests refused. Not connected to
the real engine, not a service, and the command line does not use it yet.

## Refactoring (2026-11-14 code read: of the 64 audit findings, 20 fixed on main, 41 open, 20 new)

Five refactors that close most of them. Each needs a short plan shown to the owner first.

| # | Refactor, in plain words | Mark | Closes |
|---|---|---|---|
| R1 | The engine lives inside the command-line program (27,000 lines). Move it into a library that takes its log, clock and secrets store from outside, so each can be swapped and tested. | WAITING | hardest; the stress tool must exist first |
| R2 | "Save a file safely" is hand-written about 9 times and one copy already skips a step; bookmarks are stored by two separate pieces of code. One safe-save, one bookmark store. | WAITING | also hole 17 |
| R3 | Every package copies its own start-up, retry and life-cycle code (19 copies of start-up alone). One shared package runtime. | WAITING | also holes 9, 19 |
| R4 | Settings files were read in different ways and old file formats were still accepted in many places. Old formats are now refused with a plain message naming the way out; two empty crates and a dead runner are gone (merged 2026-11-15: 960 tests, 71 smoke cases). Still open: settings files read in three places (see R5). | FIXED in part | merged |
| R5 | Limits, scoring weights and small helpers fixed in code or copied (dates 5 times, hex 13). Limits become settings; helpers get one home. | WAITING | also hole 13 |
| R6 | The command line grew one command at a time: 21 top-level commands, three pairs that do the same thing, verbs that differ from one to the next, most working on files beside a stopped engine. One tree, one set of verbs, every command through the front door. Owner asked 2026-11-14. | WAITING | part of the front door, step 5 |

Came up clean: no dependency loops, no vendor or protocol names in the core crates, no crash
on outside input, no fixed ports or waits outside tests.
