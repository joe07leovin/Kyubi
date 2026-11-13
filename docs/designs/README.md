# Designs

`kyubi-ui.html` is the target for the web app (WANT item 7). Open it straight from the file
system; it needs no server, no network and no build. `kyubi-ui-first.html` and `kyubi-ui-v2.html`
are the earlier versions, kept for reference. `home-export/` holds the colours, type and spacing
every version uses.

## The spine

Kyubi turns archaic, siloed plant knowledge into reusable context. Every screen serves one of six
steps, always in this order: **find, read, understand, decide, send, act**.

| Step | Screen | |
|---|---|---|
| find, read | In | what is on the network and in the files; every reading sealed |
| understand | Model | names, kinds and meaning, each with why, who and when |
| decide | Approvals | every change: proposal, rehearsal, promote, history, undo |
| send | Out | readings and confirmed context to other systems |
| act | Rulebook | rules calculate; approved writes act, confirmed by readback |

Home shows the six steps left to right and the "N things need you" list. A new site is set up in
the same six steps, whichever way in (Ask, form, from a bundle). Settings holds what is set once.
One verb for every change: **promote** (with a signature). One version nesting: a bundle holds an
edition (schema + naming + dictionary) plus sources and profiles, destinations and layouts, rules,
write policies and recipes.

## WANT item, screen, what you see there

| WANT item | Screen | What you see there |
|---|---|---|
| Sealed local log (WAL), verify, export | Settings › Plant computers | log size, Verify, Export a day |
| Shared core knows no adapter; one adapter path; 1b | Settings › Adapters | every reader and sender is an installed package |
| 1c Kokonoe from the log or a verified copy | Out (header), Settings › Plant computers | one sentence; no switch |
| 2 Credentials as references | Settings › Secrets | `env:NAME` references only |
| 2a IEC 104, 2a2 Omron FINS, 2a4 the basics | Settings › Adapters | readers with their profiles |
| 2a3 egress packages, databases and webhook, 2a3a7 | Out | destinations, still to send, last confirmed, far side |
| 2a3a schema, 2a3a2 naming, 2a3a4 edition and lock | Settings › Versions and files | the bundle ⊃ edition nesting, hashes |
| 2a3a3 bench, 2a3a3a draft packs | Settings › Versions and files | bench score line; drafts named as outside any edition |
| 2a3a3b dictionary, sort of a signal | Model › Dictionary | sentences per kind; revealing words |
| 2a3a3c names from files | In › Finding (places), Approvals (names) | file kept by hash; names as proposals |
| 2a3a3d sealed through, may repeat | In › Sources (state column) | "sealed through 14:02 · may repeat" |
| 2a3a3e finding devices | In › Finding | files, listening, asking on a promoted range; Stop; Never ask; Found |
| 2a3a3f finding files, what is missing | In › Finding (places), In › Missing | who holds it; point at a file, does not exist, tell Ask |
| 2a3a4 the plant's memory | Model › Plant | why, who, when and version on every name and limit |
| 2a3a4a context delivered | Out | assets, parts, points, batches per destination; layout per destination |
| 2a3a4a2 batches | Model › Batches | window per batch, open or proposed |
| 2a3a4b remaps, variance | Model › Plant (Remap), Approvals, Model › Dictionary | correction or change, why, rehearsal; words people correct |
| 2a3a4c try, promote, undo, many sites, Git, conflicts | Approvals, Home (bundle line), Settings › Sites, Settings › Versions and files | one change path; undo; offers; file tree; conflict side by side |
| 2a3a4d starter recipes | Out › Starter recipes | "not ours, you own it", health, propose installing |
| 2a3a5 pilot loop, opt-in export | Settings › Versions and files | "Read what would be sent" |
| 2a3a6 version labels | In › Sources, Out (far side) | what the far side announced |
| 2a3a6a profiles, retiring versions | In › Sources, Home (source row), Settings › Adapters | profile, hash, Replace profile; vendor retiring warning |
| 2a3a6b business template, item 3 | In › Business fields | mapped, unmapped kept raw, changed layout, one asset across systems |
| 2a3a6c names a customer can change | Out (layout column) | layout file per destination, Replace layout |
| 2a3b2 stress test, smoke run, clean-up, Linux = Windows, starter kit | none | engineering guarantees, not screens |
| 2a3c adapter health, metrics | In › Sources, Out, Settings › Plant computers | last value, rate, down since, still to send; metrics address |
| 2b rules, rehearsal; 2b2 starter rules, doubtful readings | Rulebook, Approvals | when / take / do / result; late, waiting for readings; doubtful marks |
| 2c signing and roles | Settings › People, Approvals (signature slots) | two people for rules and writes |
| 4 writes with readback, one door, spreadsheets | Rulebook, In › Business fields | runs, reconcile, write policies, the one door; drop a spreadsheet |
| 5 Nexo, sites, outbound link | Settings › Sites, Settings › Plant computers | sites list, link state |
| 6 Ask | Ask panel (every screen), Settings › Ask | drafts proposals only |

## Shown here, not built yet

Everything except what WANT lists under "Working now". In particular: the web app itself, Ask,
rules and rehearsal, signing and roles, bundles, promote and undo, Git mirroring, conflicts,
finding devices and files, the missing list, batches, context tables at destinations, recipes,
write policies and reconcile, business readers against real systems, Nexo and many sites, the
metrics address, and the opt-in export. NATS, RabbitMQ, Snowflake, Databricks and S3
destinations are not offered in "Add a destination" until they ship. All numbers, sites, people
(r31, r33 ...) and addresses are made up.
