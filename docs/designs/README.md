# Designs

Every screen design lives here on main, so nothing waits on a side branch. Open a file in a
browser to see it. Newest first.

Design system (tokens, type, spacing, motion, checks): kyubi-design-system.md.
Screen parts (every screen is built only from these): kyubi-ui-components.md.

Design principles that bind every screen (and say how to read the designs below): .claude/skills/kyubi-ui-design/SKILL.md.

| File | What it is | Made | Status |
|---|---|---|---|
| kyubi-ui-v26.html | The owner's v26: all sites and impact of a fault on Home, data flow per site (sources, edge, outputs), Ask with its structural fix, roles to view as, a new PLC found, add an adapter | 2026-11-17 | Owner's, the current target |
| kyubi-ui-v3.html | New-site set-up, screen by screen: name, schema, In, tag names, Out, check and start | 2026-11-14 | Waiting for the owner's reaction |
| kyubi-ui-one-spine.html | A builder's attempt at one coherent mockup: one spine, one change path, three ways into a new site | 2026-11-13 | Draft; not accepted. The owner's method is screen by screen, not a whole rewrite |
| kyubi-ui-v2.html | The owner's second mockup | 2026-11-13 | Owner's |
| kyubi-ui.html | The owner's first mockup | 2026-11-13 | Owner's; superseded by v26 |
| home-export/ | The Home screen exported with exact colours, type and spacing | 2026-11-13 | Reference for building |

Engine designs (technical, read with the lane brief named inside each):

| File | What it is | Made | Status |
|---|---|---|---|
| naming-evidence.md | Naming from behaviour: value patterns, events, honest answers | 2026-11-19 | Owner agreed; lane briefed |
| lean-core.md | Lean core: a small base and optional roles, install profiles as data | 2026-11-19 | Owner asked; lane briefed |
| v27/ | Screens: Home (Nexo), Site, Model (Plant, Ontology), Decisions, Source, Form; NOMOS dial tokens | 2026-11-20 | Agreed |
| install-devops.md | Install, storage paths, encryption at rest, DevOps scripts from the model, starter stack | 2026-11-20 | Design, M2 |
| learning.md | Learning: kinds, packs, dataset builder, trainers, ONNX runtime, CPU not GPU | 2026-11-20 | Design, parked |
| core-split.md | Core split: small contract, features in own crates, open records | 2026-11-20 | Brief |
| clr-core.md | One model, many languages: profiles compiled into tables | 2026-11-18 | Merged |
| rules-engine.md | The rules engine | 2026-11-17 | Being built in rounds |

Records of how each was made: tasks/lanes/ui-mockup.md, tasks/lanes/ui-onboarding.md.
The working web screen is built in phase 2, after the front door is connected to the engine.
