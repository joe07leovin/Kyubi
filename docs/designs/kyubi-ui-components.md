# Kyubi screen components (inventory of v26)

Owner rule 2026-11-18: a screen is built only from these parts. A visual pattern drawn twice
is a fail; a new pattern is added here first (name, where used, data it takes), then built
once. Taken from docs/designs/kyubi-ui-v26.html, all seven screens (#home #sources #approvals
#rules #model #outputs #settings). Each part: one component, its own tests (empty, loading,
error, stale, full; keyboard; screen reader), tokens only, strings from the strings file.

## Shell (on every screen)
- **DismissButton**: one labelled close x, shared by AskPanel and FaultBanner; takes the
  accessible action label and callback. Uses the common focus, press and disabled states.
- **NavRail**: left menu; icon + label; a count badge (Approvals 14); Ask and Settings at the
  bottom; the current screen marked. Used: all.
- **TopBar**: "Home" link, "Viewing as" with the role picker (the person and role the door
  identified; other roles listed but not choosable, a role comes with its own login), theme
  switch, Log out. Used: all.
- **AskPanel**: right side panel; "Beside you on <screen>"; suggested questions for this
  screen; input and Send; New; close. Closed by default (owner 2026-11-18); opens from the
  Ask item in the NavRail; the choice is remembered per viewer. Used: all.
- **FaultBanner**: the one banner (see the UI skill's banner rule), compact as v26: one
  headline line, one detail line, links and the one action on the same row, "Show N more"
  collapsed, a close x remembered per viewer until the fault changes. Used: Home, Sources (any screen).

## Page structure
- **PageHeader**: title, one summary line, breadcrumb, actions on the right (Install an
  adapter, Add a source, New rule, Add a destination, New site, Signed rules). Used: all.
- **SegmentedTabs**: tabs with optional counts; two kinds, scope (Site A 9 / Site B 1 /
  Across sites 2) and view (Systems / Schema / Documents / Missing 6; Plant / Ontology / From
  drawings; Sentence / YAML in Git; Rules 9 / Names used 1 773; All 14 / Tag names 3 ...).
  Used: Sources, Approvals, Rules, Model, Outputs.
- **Panel**: titled card with optional subtitle and header action. Used: all.
- **ListDetail**: list on the left (optional search, grouped headings, selected row, counts
  on rows), detail on the right reading the selection. Used: Model (plant tree + machine),
  Rules (rule list + rule), Settings (side menu + section), Home (sites + selected site).
- **SideMenu**: plain vertical section menu. Used: Settings.

## Data display
- **DataTable**: columns, row state tint (stopped red, late amber), expandable rows (chevron),
  grouped sections with a heading row and count, optional checkbox selection with a bulk
  action ("Sign selected", "0 selected"), mono cells. Used: Home (sites), Sources, Approvals,
  Outputs, Settings, Model (measures).
- **NamingTable**: the DataTable for tags to name: one row per tag (tag, proposed name, why,
  confidence, Confirm / Correct / Reject), machine heading rows with "Confirm all sure" and
  "I am starting it now", one evidence select, details on demand. Takes the unsure view. Used:
  Model (Needs naming), set-up Form (Tag names).
- **SourceCell / ItemCell**: icon + name + mono subline (protocol and address; kind). Used:
  Sources, Outputs, Approvals.
- **StatusText**: state word with its icon and meaning colour (Reading, Sending, Ready to
  sign, Running, Late, Down, Stopped, Fault, Affected, Accepted, Refused). Used: all.
- **Age**: relative time ("1 s ago", "6 min ago", "Last at 09:11") with the stale marker.
  Used: Sources, Outputs, Model, Home.
- **Chip**: small label: site (Site A), origin (Suggested by Ask), category (Names data,
  Writes to a device), condition (In testing, Runs at Site A). Used: Approvals, Rules,
  Sources, Outputs, Settings.
- **DetailList**: label / value rows (Relations, Context, rule Type / Signed by / Version /
  File). Used: Model, Rules, Home (site panel).
- **NumberedList**: numbered impact lines (Affected now 1-4). Used: Home.
- **BigNumber**: one large count with its sentence and link (Not sent yet 302). Used: Outputs.
- **VersionList**: versions with state (v5 in use, v6 waiting) and a note. Used: Outputs.

## Pictures and cards
- **FlowMap**: columns of nodes, links with state (ok, broken red with x, late, testing
  dashed), a centre node with stats, selection raised to the page. Used: Home (how the sites
  connect), Sources (data flow); later Nexo, impact, Outputs.
- **NodeBox**: one box of the flow map: name, subtitle (211 tags, read with Siemens S7),
  warning line, state badge. Used: inside FlowMap.
- **StatsCard**: titled card with labelled figures (Sent, Delivered, Errors), a bar, a
  footer (Built in, v1.4.0), state badge. Used: Outputs (sending adapters), Sources (edge
  box), Settings (bundles).
- **StepChain**: numbered boxes joined left to right (Starts when / Looks at / Does /
  Result). Used: Rules.
- **DiscoveryStrip**: dashed strip with a found item and one action (New PLC found ...
  Connect). Used: Sources; later Model (suggested from P&ID).
- **StepList**: the set-up steps as one narrow list at the left of a full page, progress and
  summary in one (owner 2026-11-19): done steps show a tick, the title and the chosen value and
  open to be changed; the current one is marked with what it still needs; later ones are plain;
  actions that leave the steps ("Start from a template", "Ask instead") sit at its foot. The
  current step alone fills the right, Back / Continue at its bottom right. Takes steps (id,
  title, state, line, open) and the foot. Used: Set up.
- **ChoiceCards**: options compared side by side, one to pick: a native radio group drawn as
  bordered cards (title, a short flag such as "In use here", detail lines). Arrow keys move
  between them. Takes label, name, choices (id, title, detail, flag), selected. Used: Set up
  (schemas; adapters for a source or an output).
- **TextField**: one labelled text input, label above, the refusal reason under it
  (`role="alert"`, `aria-invalid`). Takes id, label, value, type, placeholder, error. Used:
  Login (token), Set up (site name; later every adapter-declared field).
- **InlineAsk**: one-line input + Ask button scoped to the thing on screen ("Ask to change
  this rule"). Used: Rules; later Model.

## State (best practice, owner 2026-11-18)
- Engine data through one server-state cache (TanStack Query): one cache entry per engine
  question, shared by every part that shows it, refresh and staleness from the engine's
  screen settings, mutations (confirm, correct, sign) update every view that shows the
  changed thing. Not answering clears values (old values are never shown as live).
- Page state in the URL (site, tab, selected node or row, opaque paging cursors) so a view can be reloaded
  and shared; one small context for what does not belong in the URL (theme, Ask open, current fault dismissal). Ask starts closed; those viewer preferences are remembered locally, isolated by browser profile and front-door origin.
  No other global store.
