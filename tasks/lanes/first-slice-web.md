# Slice 1, part B: the web app
Status: BRIEF (owner 2026-11-17)

Branch: main-work/first-slice-web, from origin/main-work/first-slice (merge it whenever it
moves: Part A pushes the slice's contract and the fake engine first). Never push to main.
Prompt: `Read rules.md, tasks/lanes/first-slice.md and tasks/lanes/first-slice-web.md on branch main-work/first-slice-web, then build part B.`

## Brief
Rescoped by the owner and reviewer 2026-11-18. Part A (merged to main 2026-11-18) already built
web/: React 19 + TypeScript strict, Vite, the typed client checked against the contract, the
composite parts, Home, Sources and Model, 36 Vitest tests, an accessibility check, a
no-outside-requests check, a first Cypress spec. Part B is now the design pass and the finish,
not a rebuild. Branch: main-work/first-slice-web (already at main).

Read first: .claude/skills/kyubi-ui-design/SKILL.md (binds; it names the four other web skills
in .claude/skills/ and which one wins), tasks/lanes/first-slice.md, web/README.md.

Decided (do not reopen without a reason in Result):
- Stack stays: React 19, Vite, TypeScript strict, no UI kit (no shadcn, Tailwind, MUI), own
  composite parts, CSS variables in web/src/styles/tokens.css, own small icon set, no chart
  library in this slice. Any new package: licence and advisory checks, reason in Result.
- Static files served by the front door; no Next.js, no Node at run time, no outside requests.
- Data: the existing polling with intervals and page sizes from the engine's screen settings;
  no client cache library unless a measured problem needs one.

Do, in order:
1. Design audit of the three screens and the parts against the Kyubi skill's checklist, the
   AI-slop list and the four skills (Vercel React best practices and composition patterns,
   ui-ux-pro-max UX and accessibility rules, bencium's reasoning). Write the findings in
   Result as a table: screen or part, finding, rule, what you changed or why you kept it.
   Question v26 where it is weak; the design is the idea, not the spec.
2. Tokens to NOMOS restraint: keep the warm neutral ground, ink and one action colour; colour
   only for meaning (fault, stale/uncertain, confirmed, selection); tabular figures for every
   number; one type scale. Show every token you changed, old and new, in Result.
3. Fill the gaps the slice still owes, each with a test: every part in empty, loading, error,
   stale and full states; 2,000 unsure tags paged and responsive (measured, not assumed);
   values never shown as live when stale (age visible); units on every number; keyboard
   only through all six goal steps.
4. Performance and structure pass with the Vercel rules that apply to a Vite single-page app
   (no waterfalls, no inline components, derived state in render, stable callbacks) and the
   composition rules (no boolean-prop piles; explicit variants).
5. Screenshots of the three screens on the simulator (fake engine or MELSEC) in Result. The
   owner and the reviewer judge the screens on the live plant on the laptop; plant
   screenshots never go in the repo.
What breaks (tests): as above, plus a stale confirm shows the reason and reloads; the engine
unreachable drops every value.
Check: npm ci; lint; type check; Vitest; npm audit; licence check; build; `python3
tools/checks.py web`; the audit table, token table and screenshots in Result.

## Result
