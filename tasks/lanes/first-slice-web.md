# Slice 1, part B: the web app
Status: BRIEF (owner 2026-11-17)

Branch: main-work/first-slice-web, from origin/main-work/first-slice (merge it whenever it
moves: Part A pushes the slice's contract and the fake engine first). Never push to main.
Prompt: `Read rules.md, tasks/lanes/first-slice.md and tasks/lanes/first-slice-web.md on branch main-work/first-slice-web, then build part B.`

## Brief
Goal: the browser half of slice 1 (tasks/lanes/first-slice.md: the six goal steps, the design,
the web code rules and the UX rules there all apply). Build the React + TypeScript app in
`web/`, against the front door with its fake engine (`cargo run -p kyubi-front-door --example
front_door`, updated by Part A with this slice's views), so nothing waits for the real engine.
Order:
1. Before Part A's contract lands: the project set-up (Vite, strict TS, lint and type check in
   tools/checks.py, Vitest, Testing Library, Node fetched by tools/build_setup.py, npm audit and
   licence check), design tokens from docs/designs/home-export, the strings file, the screen
   registry, and the generic composite parts (panel, recursive tree, table, status badge, empty
   state, confirm dialog, page frame with the left navigation of v26), each with tests.
2. After the contract lands: the typed API client (checked against the engine-api types), and
   the three screens: Home (sources and health), Sources (each source, readings with meaning,
   gaps), Model (plant tree, unsure tags with guess, confidence and reason, confirm, correct,
   confirm all look-alikes, unknown words). Other menu entries show "not in this version".
3. `npm run build` gives web/dist that Part A serves; no request outside the door at run time.
What breaks (each needs a test): every part in empty, loading, error, stale and full states;
a confirm refused because the view is stale shows the reason and reloads; 2,000 unsure tags
stay paged and responsive; the engine unreachable is shown plainly, never old values as live;
accessibility checks pass; lint finds no literal text, no magic numbers, no any.
Check: npm ci; lint; type check; Vitest; npm audit; licence check; build; a short screen
recording or screenshots of the three screens on the fake engine in Result.

## Result
