# Designs

Every screen design lives here on main, so nothing waits on a side branch. Open a file in a
browser to see it. Newest first.

Design system (tokens, type, spacing, motion, checks): kyubi-design-system.md.
Screen parts (every screen is built only from these): kyubi-ui-components.md.

Design principles that bind every screen (and say how to read the designs below): .claude/skills/kyubi-ui-design/SKILL.md.

| File | What it is | Made | Status |
|---|---|---|---|
| source-map.html | The Map of a source (Modbus example; same shape for S7, EtherNet/IP, OPC UA, PLC/SCADA readers): steps as marks (connected, identified, map, physics, need you), device identity, summary, register/tag table with value, evidence and state, inspector "why Kyubi thinks so", conflicts to resolve, one Confirm. Located in Set up › Sources (after Connect) and Site › In › a source › Map tab; open items in Notifications › Waiting for you | 2026-11-24 | Owner approved |
| relationships.html | Model › a machine › Relationships: neighbourhood graph (is a, part of, has part, feeds, fed by; missing must-haves amber dashed), facts in words, schema rules checked live (must/can/must not have, with the signal found or Find it), change by sentence → Decisions, how it lands in SQL (tables + foreign keys) | 2026-11-23 | Owner approved |
| site-readings.html | Site › In: sources list with selected/hover/failing/stale tints; latest readings grouped by origin path (collapsible, path only in the header), one row per signal: equipment, signal, value + unit, 10-min sparkline, quality tint, time; search; By device / Flat; grouping switches to the model once named | 2026-11-23 | Owner approved |
| notifications.html | No fault banner: a bell in the top bar with a dot (red fault, amber warning, none when well; never a number) opens the same right panel as Ask with Now / Waiting for you / Earlier, each item with its action; a new fault shows a 4 s toast under the bell, then lives in the panel | 2026-11-23 | Owner approved (supersedes "fault banner on Home and Site") |
| ask-panel.html | Ask as a 400px panel beside the page (never covers it): conversation thread, tags used as chips, "Open the draft", example questions when empty, growing input with Attach + one primary Ask. Behaviour: slides in/out 200ms transform while the page narrows in step, focus to input, Esc/✕ close, stays open across screens keeping the thread, resizable by its left edge (remembered), Ask in top bar + Ctrl+K, no motion when reduced-motion | 2026-11-23 | Owner approved |
| rule-history.html | Rules › a rule › History: versions with who changed, who approved and why; compare any two in plain words (was → now), what it means in firings, exact line diff folded; going back makes a new version | 2026-11-23 | Owner approved |
| rule-tests.html | Rules › a rule › Tests tab: each test in plain words with example-reading graphs and what must happen; failing test explains itself and blocks Save; add a test by saying it, from a real moment, or by copying; versioned and approved | 2026-11-23 | Owner approved |
| source-connect.html | One generic source form for every adapter, from its manifest: Essentials only (address, port, login, certificate summary), Advanced (N) with the package's defaults, Connect discovers what is there as tick boxes (ticking writes the adapter's own settings), wire language detected, refusals in plain words; pictures source-connect.mockup-{empty,found,refused}-* | 2026-11-23 | Mockup, waits for the owner |
| name-checking.html | Name checking while typing in Rules and Ask: red (not in site, did-you-mean), amber (valid, placeholder), blue (units/style), autocomplete from the real tags; Save blocked while red | 2026-11-23 | Owner approved |
| model-languages.html | Model › Languages term review, source languages on Site › Tags and label language per output | 2026-11-27 | Owner review |
| site-tags.html | Site › Tags: the ONE screen for naming tags (replaces Model › Names, which becomes a count linking here). Naming pattern folded into one line; one table grouped Fits the pattern / Kyubi suggests (evidence and confidence) / Needs a place; one primary action; past readings behind a disclosure. Any-day view; the set-up banner of the 2026-11-22 version still applies | 2026-11-26 | Owner approved |
| learning-screen.html | Learning: v27 layout (list left, one learning right). Outside-normal readings first, each with unit, normal range, trend link and Real fault / Not a fault; what it learned as normal with units and state names; Learns from; Version and use | 2026-11-26 | Owner approved |
| home-export/ | The Home screen exported with exact colours, type and spacing | 2026-11-13 | Reference for building |

Engine designs (technical, read with the lane brief named inside each):

| File | What it is | Made | Status |
|---|---|---|---|
| naming-evidence.md | Naming from behaviour: value patterns, events, honest answers | 2026-11-19 | Owner agreed; lane briefed |
| lean-core.md | Lean core: a small base and optional roles, install profiles as data | 2026-11-19 | Owner asked; lane briefed |
| v27/ | Screens: Home (Nexo), Site, Model (Plant, Ontology), Decisions, Source, Form; NOMOS dial tokens | 2026-11-20 | Agreed |
| v27/documents-plc.html | Screen mock: Model › From drawings for a PLC program file (machines first, filing as the one action, all findings searchable) | 2026-11-25 | Approved, built (plc-file-view) |
| compact-header/documents-plc.html (+ -1366x768.png) | Compact chrome for every screen: one app bar (place / page, tabs, live, box, Ask) sharing the rail's background; the subject's name, facts and actions on one line; one text size, hierarchy by weight and ink; Lucide icons as in components/Icon.tsx; the "K" stands for the existing Kyubi logo | 2026-11-26 | Approved for dev |
| install-devops.md | Install, storage paths, encryption at rest, DevOps scripts from the model, starter stack | 2026-11-20 | Design, M2 |
| learning.md | Learning: kinds, packs, dataset builder, trainers, ONNX runtime, CPU not GPU | 2026-11-20 | Design, parked |
| language-packs.md | Language packs: Kyubi's model as the language in the middle; a file per language beside the dictionary (labels, words, folding rules, link words), naming in the source's languages, labels per output with a stated fallback, packs filled from the seeded sources' own labels | 2026-11-27 | Design, in scope (fs-split lane) |
| core-split.md | Core split: small contract, features in own crates, open records | 2026-11-20 | Brief |
| clr-core.md | One model, many languages: profiles compiled into tables | 2026-11-18 | Merged |
| rules-engine.md | The rules engine | 2026-11-17 | Being built in rounds |

Records of how each was made: tasks/lanes/ui-mockup.md, tasks/lanes/ui-onboarding.md.
The working web screen is built in phase 2, after the front door is connected to the engine.
| icons/ (sato.svg, hashi.svg, preview) | Place icons: Sato (a site's Kyubi, two houses with swept roofs) and Hashi (multi-site bridge, formerly Nexo); outline, 1.5 stroke, 24 grid, for components/Icon.tsx | 2026-11-26 | Approved |

Languages review variants: [current](model-languages.html) and [hierarchy pilot](model-languages-pilot.html).
