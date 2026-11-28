# Plant walk, 2026-11-27 (main efbae441 on the pilot plant)

Every screen opened once, read only, with the calls each page made recorded. Owner's own
findings from the same evening are included. Fixed items are struck here with the commit.
Owner: the reviewer fixes this list; the builders keep their lanes.

## A. Broken (wrong result or blocked path)
| # | Where | What happens | Cause as far as known |
|---|---|---|---|
| A1 | Every page | The door answers 429 "Too many calls" to one or more calls on every page load; panels show "Kyubi is busy" (set-up Sources and Outputs, Settings > Ask, machine Relationships). | The shell asks for writes, learning, rules, kind and link proposals, set-up choices and first-run on every page, at once, above the door's per-caller limit. Reads themselves answer in under 50 ms. |
| A2 | Every page | `kind_proposals` is called 3 times per page (15 on one) and always answers 501 "not available". | The web calls an operation this engine does not have, and repeats it. |
| A3 | Set-up > Sources | The installed MQTT card repeats (owner saw it without end); the list offers "Adapters 3", not the 30 packages the engine returns. | Settings > Packages shows the same two packages six times: each upgrade left another installed revision with the same version, and the list is keyed by name. |
| A4 | Upgrade | A build two days newer refused the settings store with "configuration values or revision integrity are invalid". | The store is refused when a section gains a field; no upgrade, no cause in the message. Worked round by setting the store aside. |
| A5 | Install | The installed program reads context/dictionary and other folders from the source tree it was built in; moving that tree stops a restart. | Paths compiled from the source folder are read at run time. |
| A6 | Access | The screens cannot be opened from another computer: `kyubi run` refuses any address but 127.0.0.1, although the door supports TLS and logins. | Hard rule in the screen role. |
| A7 | Home > New site | Opens the existing site's signed set-up at step 6 of 6. | No new-site path on a box that has a site. |
| A8 | Model > machine > History | "Not available in this version". | Region without a feature. |
| A9 | Phone width, Home | The site map collapses into columns one letter wide; unreadable. | No narrow layout for the map. |

## B. The product does not do its job on real data
| # | Where | What happens |
|---|---|---|
| B1 | Model, Site | All 5 machines are "Type not declared"; measures are "reading" or "Not classified". A PLC program file is filed and "adds 1,141", yet Decisions shows 0 names, 0 relationships. Nothing read from the document reaches a proposal. |
| B2 | Learning | Five packs "learning", each "0 readings seen", on a plant with 5.4 million readings: no pack is bound to this plant's signals and nothing says why. |
| B3 | Site, Model | Values without a unit ("no unit", "No unit set") where the source gives none; nothing proposes one. |
| B4 | Rules | None, and no rule can be judged until B1 gives machines a type. |
| B6 | Model > Plant | Owner 2026-11-27: the relationships must show the ENTIRE plant, not only what is around the selected machine: "it makes no sense otherwise". Today the graph draws one machine, its parent and its measures. Wanted: the whole plant drawn once (areas, machines, what feeds or drives what), laid out as the plant's own diagram where one is filed, stable between visits; selecting a machine highlights it and its links in place and opens its detail beside the graph, it never replaces the picture. Readings are not drawn as parts. Both kinds of relationship are shown together, never one or the other (owner: "it is not either or, it is both"): what a thing IS (its type and that type's parents, with the must have / can have / must not have statements it inherits, WANT 2a3a3b) and what it HAS (its parts and what it is part of), beside what it feeds or drives. Each kind is told apart by its line, not by a switch that hides the other; today the screen draws only part-of and says "Type not declared". Built from what the project already has, nothing new invented (owner: "we have the ontology grammar"): the dictionary's `[grammar]` verbs and sentences in context/dictionary (is a = parent, has part = part, must have, usually has, can have, must not have, must not have both; e.g. "tank is a vessel", "tank must have level") and the schema pack's link kinds with their words and shapes in context/schema (feeds / fed by, drives / driven by, part). The screen reads the kinds of line and their words from those tables through the engine; no relation name or list in web or Rust code, so a pack that adds a verb or a link adds a line. Must hold for a plant of thousands of machines: areas collapse, the engine returns the graph in bounded pages, nothing is laid out per refresh. |
| B5 | Model > Schemas | "This site has no schemas yet" while set-up says the schema is isa95. |

## C. Words and things an operator should never see
| # | Where | What |
|---|---|---|
| C1 | Home, Site, Out | "readable-evidence-v2 / sealed-sql-row-v1 / timescaledb-ordinary-table-v1, No physical address declared" as the description of an output, three times on one screen. |
| C2 | Set-up > Check and sign | Two bare 64-character revision hashes. |
| C3 | Settings | "Select the pattern pack under [patterns] in naming-evidence.toml ... add an [[evidence]] entry": tells a person to edit a file. "Run the Kyubi installer again and pick Modify" on a box that had no installer. |
| C4 | Model > From drawings | "Search index: hashed-ngram, 36,776 passages, 43.7 MB in memory". |
| C5 | Model > machine | "A Type not declared, <area>. Type from <schema>." ; "No must-have statement is declared for this type." ; tab "Now 2". |
| C6 | Model > Relationships | "In the database" lists table definitions. |
| C7 | Home | "Nexo" (renamed Hashi); a legend "Broken  Late" with no marks. |

## D. Layout and hierarchy (owner's verdict: everything in one plane)
| # | Where | What |
|---|---|---|
| D1 | Site > In, Kept, set-up 6/6 | Name at the far left, value at the far right, the row empty between. |
| D2 | Model > Relationships | Large empty area, small faint boxes in a corner; readings drawn as parts. |
| D3 | Site > Kept | One-at-a-time dropdown to add signals; chips run off the edge; lines without a legend. |
| D4 | All | One text size and weight for names, values, labels and notes. |

## Fixed
- A1, A2 in code: main-work/shell-calls (6d7bdf0a). The door tells the page its per-caller limit (screens.calls_at_once), the page queues behind it, and an operation the engine lacks is asked once. Not yet on the plant: needs the next update and a walk.
- A1 on the plant only: per_caller raised from 4 to 16 on 2026-11-27 20:00; a second walk showed no refused call.
- A3 in code: the cause was the engine listing every pin an upgrade keeps for running connections as a further package. main-work/packages-once (fb199f88): Set-up and Settings list a package once. main-work/add-source-repeat (b704a6ad, UX lane): the chooser also offers the packages that came with the program and are not installed yet. Not yet on the plant.
- A4 in code: main-work/settings-upgrade (95f39cef, 103 crates). A settings revision written by an earlier layout is carried into the current one: stored values kept, new settings at the shipped default, removed ones dropped by name, stored as a new revision by "upgrade" on top of the old one. A value that cannot be kept is refused naming the setting; a damaged store (hash broken, a key twice) is still invalid and never repaired with defaults. Proven on a copy of the pilot plant's own refused store: it opens, the one new setting (gateway.dispatch_per_s) is at its default. This reverses the earlier "refused, never upgraded" rule for stored settings; exported settings documents of old versions are still refused.
- A5 in code, and the diagnosis corrected: the release package already ships the data folders beside the program (packaging/data-folders.toml); the pilot plant was installed by hand without them, and a release build silently fell back to the source tree. main-work/installed-whole (76d58aaa): only a development build reads the repository; `kyubi run` refuses an install without its data folders and names them; the learning packs (config/learning) join the shipped list, they were missing from every release form. Proven with a release build on a trial copy: alone it refuses naming seven folders, with them it runs. The plant itself gets its folders at the next update.
- A6 in code: main-work/network-door (bfcebe7f). `kyubi run` opens the screens on an address other than this computer's own only encrypted ([tls]) and only once someone can sign in (a token identity, or the admin the first run made); the browser set-up with its one-time code is never offered to other computers; each refusal says what to add. Proven on a throwaway site with a release build: admin made on 127.0.0.1; network without [tls] refused; with [tls] the laptop signed in over https, no login and a wrong password got 401, plain http got no answer. Not yet on the plant.

## Second walk, 2026-11-28 00:52, plant on main 1009f6b6 (installed with its data folders)
Every screen again, read only, the door back at per_caller 4.
- A1: no call refused for too many calls (was more than 100), no page shows "busy".
- A2: the missing operation is asked once per page load (24 in the walk, was 80).
- A3: Set-up > Sources offers 16 adapters with the installed one once; Settings > Packages lists two packages (was six rows).
- A4: the plant's own settings store of 25 Nov was put back and carried: its revisions are now "bootstrap, upgrade".
- A5: the plant runs from ~/plant with its data folders beside the program; it no longer reads the source checkout.
- A6: proven on a throwaway site only (see above); the plant's door stays on 127.0.0.1 until the owner wants it on the network.
Still open: A7, A8, A9, all of B, C and D, G1, G2. `kind_proposals` still answers "not available" once per page: the feature's branch (main-work/kind-proposals) is not merged.

## Order
A1, A2 (every page), A3, then A4 to A6 (install and upgrade), B1 (the reason the plant looks empty), B6 (the whole plant in one picture), A7 to A9, then C and D with the new design rules.

## Asked during the walk (not defects; the reviewer builds them after B1 and B6)
| # | What | State today | To do |
|---|---|---|---|
| G1 | Owner: why not "may have when", "may not have when", "can have when", "cannot have when", "will have"? | The meanings exist, the words do not. Verbs are a table in the dictionary's `[grammar]` (text -> action: required, usual, allowed, forbidden, exclusive, parent, part). One condition word, "if it has", and a condition can only test that a part or measure is present. | (1) Data only: add the words as further texts of the existing actions (may have = allowed, cannot have / may not have = forbidden, will have = required), with a test that two texts of one action read the same. (2) Small code: the condition word becomes a list ("if it has", "when it has"). (3) Owner 2026-11-27: "when and where are a must". Two new condition forms, both data-driven words in `[grammar]`, any verb may carry either or both. WHEN = a condition on the machine's own state ("pump must have flow when running", "valve cannot have flow when closed"): the state words come from the kind's own state measure, never a list in code. WHERE = a condition on the machine's place or links in the model ("pump must have vibration where it is in a hazardous area", "tank must have level where it feeds a reactor"): the test is a place or a link kind from the schema pack. (The reading of "where" is the reviewer's; shown to the owner with these examples.) A when-condition is checked against live state and makes an expectation that only holds in that state; a where-condition is resolved from the model when it changes. Contradiction checks, the bench and the sentence parser's refusals cover both. Earlier wording of this point: "when <state>" as a condition on the machine's operating state ("pump must have flow when running"), checked against live state; today no sentence can say that. |
| G2 | Owner: when and where also place a rule in the rules grammar; check rules before building G1. | Checked 2026-11-27 (WANT 2b, kyubi-rules-lang, role-rules word tables; not the whole engine). The rule language is when / take / do / result; a rule's scope is one named machine or a kind (= every machine of that kind); conditions are expressions over the dictionary's names. "When" is already the rule's condition word. "Where" in a rule today means where it RUNS (plant or cloud, site scopes, destination), not which machines by place or link. | One meaning per word across dictionary and rules, one evaluator. (1) A dictionary sentence with "when" is not checked by a second mechanism: it compiles to a rule in the existing rule language (scope = the kind, when = the state condition, result = the expectation not met), rehearsed and signed like any rule, so it appears in Rules and replays over history. (2) "Where" as a selection of machines by place or link becomes part of a rule's SCOPE as well ("every pump where it feeds a reactor"), which rules cannot say today; the existing run-place fields keep their meaning under the words "runs at" (owner agreed 2026-11-27); the word itself sits in the rules word table, not in code. (3) Refusals: a dictionary sentence and a hand-made rule that contradict each other are refused naming both. Read the rules engine fully before writing any of it. |
| G3 | Owner 2026-11-28: show the generated plant screen in Kyubi before it is published to a SCADA. | Today the generator writes files for Ignition and FUXA; nothing shows the result in Kyubi, and a publish is a builder's step on the mini. | One drawing, two places: the whole-plant picture of B6 and the screen a SCADA gets are the same generated view from the same pack. Kyubi shows it read only (live values, no operating) as the preview; "Publish to <output>" is then a reviewed, signed change like any other, showing what would change on that SCADA against what is there. A site with no SCADA still has the picture. Never a second renderer with its own look. |
