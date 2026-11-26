# Kyubi screen components (inventory of v26)

Owner rule 2026-11-18: a screen is built only from these parts. A visual pattern drawn twice
is a fail; a new pattern is added here first (name, where used, data it takes), then built
once. Taken from docs/designs/kyubi-ui-v26.html, all seven screens (#home #sources #approvals
#rules #model #outputs #settings). Each part: one component, its own tests (empty, loading,
error, stale, full; keyboard; screen reader), tokens only, strings from the strings file.

## Shell (on every screen)
- **DismissButton**: one labelled close x, shared by AskPanel and FaultBanner; takes the
  accessible action label and callback. Uses the common focus, press and disabled states.
- **Motion** (app/motion.ts): the Ask panel slides in and out, dialogs rise in, over `--dur-base`
  with `--ease-ui`, transform and opacity only; reduced motion sets every duration to 0 and the
  panel then closes at once.
- **Icon** (components/Icon.tsx, owner 2026-11-22): every icon on the screens, Lucide
  (lucide-react 1.70.0, ISC, bundled) by name, 16 px (`--icon`) or 20 px in the rail
  (`--icon-rail`), 1.5 px stroke at any size; no hand-drawn icon (tools/icons.test.ts). Package
  icons stay package data (AdapterIcon), drawn in the same stroke.
- **State** (components/State.tsx, owner 2026-11-22): `tone()` sets `data-tone` (fault, warn,
  ok, selected) and app.css tints the part's ground; never a coloured border
  (tools/states.test.ts, stylelint kyubi/edge-borders).
- **NavRail**: the still frame (v27): 64px, icon + short label (Home, Site, Model, Rules,
  Decisions; Settings at the bottom); a count beside Decisions; the current screen marked in the
  selection tone; a screen not in this version is greyed, marked "soon" and opens nothing. Used: all.
- **TopBar**: one row across the page (v27): Kyubi's logo (home) above the rail, the crumb (where you
  are), this box's name, Ask. "Viewing as", the theme and Log out live on Settings. Used: all.
- **AskPanel**: right side panel; "Beside you on <screen>"; suggested questions for this
  screen; input and Send; New; close. Closed by default (owner 2026-11-18); opens from Ask in
  the TopBar; the choice is remembered per viewer. Used: all.
- **FaultBanner**: the one banner (see the UI skill's banner rule), compact as v26: one
  headline line, one detail line, links and the one action on the same row, "Show N more"
  collapsed, a close x remembered per viewer until the fault changes. Used: Home, Sources (any screen).

## Page structure
- **PageHeader**: title, one summary line, breadcrumb, actions on the right (Install an
  adapter, Add a source, New rule, Add a destination, New site, Signed rules). Used: all.
- **SegmentedTabs** (ViewTabs): tabs with optional counts (In 4); a part not in this version is
  shown once as a tab marked "soon" that opens nothing (owner review 2026-11-20: no scattered "not
  in this version" lines; hide the feature or show it once like this); two kinds, scope (Site A 9 / Site B 1 /
  Across sites 2) and view (Systems / Schema / Documents / Missing 6; Plant / Ontology / From
  drawings; Sentence / YAML in Git; Rules 9 / Names used 1 773; All 14 / Tag names 3 ...).
  Used: Sources, Approvals, Rules, Model, Outputs.
- **Truncate** (components/Truncate.tsx, owner 2026-11-23): every displayed value (file name,
  certificate subject, address, tag name, id) on ONE line with an ellipsis; the whole text on hover
  (a screen reader reads it whole). Used: certificate summary, readings' tags, trend chips; every new value.
- **TabPanel** (components/TabPanel.tsx, owner 2026-11-23): a screen's tab bar and the open tab's
  body, 24px (--space-4) between them; the only owner of that gap. Used: Site, Model, Rules (list
  and a rule), Learning, Decisions.
- **Stack** (components/Stack.tsx, owner 2026-11-23): every list of cards or rows: one column, the
  token gap between items (tight 4, rows 8, cards 16); two items never touch. Used: the Site
  flow's In and Out columns; every new list.
- **Panel**: titled card with optional subtitle and header action. Used: all.
- **ListDetail**: list on the left (optional search, grouped headings, selected row, counts
  on rows), detail on the right reading the selection. Used: Model (plant tree + machine),
  Rules (rule list + rule), Settings (side menu + section), Home (sites + selected site).
- **SideMenu**: plain vertical section menu. Used: Settings.
- **Sections** (owner 2026-11-25, v27 documents-plc.html): a long page's content as a few
  sections one under another, 32 apart on the spacing scale, one thin rule between them and no
  box around them; each opens with a heading line (its title with a count on the left, one help
  sentence on the right). Used: Model › From drawings › a PLC file.
- **Disclosure** (owner 2026-11-25, v27 documents-plc.html): a section folded under its title
  line (title with its count, a quieter second count on the right), opened by that line;
  inside, its own search, the list and a pager. Used: Model › From drawings › a PLC file (All
  findings).

## Data display
- **DataTable**: columns, row state tint (stopped red, late amber), expandable rows (chevron),
  grouped sections with a heading row and count, optional checkbox selection with a bulk
  action ("Sign selected", "0 selected"), mono cells. Used: Home (sites), Sources, Approvals,
  Outputs, Settings, Model (measures).
- **DataTable selection** (Table `select`): a checkbox per row and one for all shown, for a bulk
  bar under the table (n selected, its actions). Used: Site › Tags.
- **CheckedText** (app/CheckedText.tsx, owner-approved docs/designs/name-checking.html): a text box
  whose names are underlined by what the syntax engine found (red: not in this site or not a valid
  name, amber: a valid new name kept as a placeholder, blue: style or units; the line's colour is
  the status token), the findings under it, each tinted by its meaning with its one fix ("Use
  PT-101", "Keep as placeholder"), and the site's real names offered for the word at the cursor
  (arrow keys, Enter or Tab take one). Takes id, label, value, context (ask, rule, setup); says
  how many red and other findings. Used: Rules (Ask for a rule; red blocks sending), Ask the data.
- **PositionCard** (features/site/Tags.tsx, owner-approved docs/designs/site-tags.html): one
  position of the tag names: what it is (a level of the schema, or Ignore) as its heading, then
  each value with its editable meaning and its count or unit. Used: Site › Tags.
- **FitSplit**: two halves side by side, tinted by meaning: what is ready (count, Ready, the
  one primary action) and what needs a look (count, Need a look, Review). Used: Site › Tags.
- **StepBand**: a set-up step opened as its own page carries one band (step n of m, the step's
  name, the way on) and a foot (Back, Next). Used: Site › Tags from set-up step 4.
- **NamingTable**: the DataTable for tags to name: one row per tag (tag, proposed name, why,
  confidence, Confirm / Correct / Reject), machine heading rows with "Confirm all sure" and
  "I am starting it now", one evidence select, details on demand. Takes the unsure view. Used:
  Model (Needs naming), set-up Form (Tag names).
- **DecisionTable**: names to decide, as v27 decisions.html: grouped by machine with the reason
  once per group, one row per tag (what, Kyubi proposes, sure), one action per row (Change, or
  Answer with no proposal) opening the correction in place; confirming is one question for all
  proposed rows, asked from the screen's foot with how they were checked. Used: Decisions.
- **RuleCards**: a rule as Kyubi reads it: When / Only if / Do blocks of cards (text, what it
  uses, how it stands now with its mark), the asked sentence above as a quote; a change shown as
  two columns of lines (same, added, removed, changed with what it was). Used: Rules.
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
- **RelationChart**: one learned relation, x against y: the mean of each band of x as a dot and
  the fitted line through them, one thin rule as the axis, the extremes written under it as
  numbers (no grid, no legend). Takes the bins, the fitted function and the words. Used: Learning.
- **NumberedList**: numbered impact lines (Affected now 1-4). Used: Home.
- **BigNumber**: one large count with its sentence and link (Not sent yet 302). Used: Outputs.
- **VersionList**: versions with state (v5 in use, v6 waiting) and a note. Used: Outputs.

## Maps (owner-approved docs/designs/site-out-map.md, 2026-11-25)
Built once, used by the output map (Site › Out › output › What goes where) and the source map
(the source's page); never a second copy for either side.
- **Aperture** (components/Aperture.tsx): a recessed window, one depth level down from its
  holder (tokens --aperture-ground, --aperture-edge, --aperture-shade; no border, no drop
  shadow, never floating). Takes children, an element and a label. Used: InlinePicker,
  PayloadPreview.
- **MapGroup** (components/MapGroup.tsx): one of the far side's own objects (a table, a card
  class, a topic, a message body): its name in words, its technical name small and mono, what
  feeds one of it ("one per machine"), its rows, or a note why the map does not fill it. Takes
  title, tech, feed, note, children. Used: output map, source map.
- **MapRow** (components/MapRow.tsx): one line of a map as a read-only sentence: the field in
  words with its technical name small and mono, an arrow, what fills it in words ("machine
  name"; "nothing" quiet), "needed", "yours", the example value from the engine ("e.g. TAC1",
  never invented); tinted only while undecided (a guess, with its reason). A button with
  aria-haspopup=listbox and aria-expanded; selected in the selection tone; opens its
  InlinePicker under itself (rows below move down). Takes label, tech, fill, example, needed,
  yours, guess, selected, open, arrow (in or out), onToggle, children (the picker). Used: output
  map, source map (and the table-name rows).
- **InlinePicker** (components/InlinePicker.tsx): the choices for one MapRow, inline under it in
  an Aperture, never an overlay: a listbox of options (words, example), the current one
  selected; Up, Down, Home, End move, Enter or Space picks, Esc, Tab or a click outside closes
  and focus returns to the row; hovering or moving onto a choice is reported (the payload shows
  it). Takes label, heading, options (id, label, example), current, onPick, onTry, onClose.
  Used: output map, source map.
- **PayloadPreview** (components/PayloadPreview.tsx): what is sent, in an Aperture beside the
  map: Will send (built by the code that delivers, the pieces a hovered or selected line
  produced highlighted, secrets masked, bounded with the rest counted) and What arrived (the
  target read back, after signing); its source and its foot. Takes view (send, arrived), items
  (place, pieces with their field), highlight, source, foot, unavailable, onView. Used: output
  map, source map (what came in).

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
- **StepList**: the set-up steps as one narrow list at the left of a full page, progress and
  summary in one (v27): a numbered dial mark per step, a tick (sage) and the chosen value once
  done, the current one marked (blued); done steps open to be changed. The current step alone
  fills the right under its place ("3 / 6 · Sources · in"), Back at the left of its foot and the
  way on ("Next: Tag names") at the right. Takes steps (id, title, state, line, open). Used: Set up.
- **Brand**: the owner's logo, the whole fox (docs/designs/logo), small, the light or dark file
  following the theme, never recoloured; the stylesheet bundles the files, no copy of the
  drawing. Optionally the name beside it. Used: TopBar (home link), first-run wizard (every step).
- **ChoiceCards**: options compared side by side, one to pick: a native radio group drawn as
  tiles (title, a short flag such as "In use here", optional detail); a last dashed tile can name
  an option not in this version. Arrow keys move between them. Takes label, name, choices (id,
  title, detail, flag), selected, later. Used: Set up (schemas), first-run step 3 (where to start).
- **AdapterCards**: adapters listed like packages in a package manager (v27): the package's own
  icon, name, version and installed state on one line, what it does, its tags; all from the
  package manifest; one marked at most. Takes label, cards (id, title, version, description,
  icon, tags), selected. Used: Set up (Sources, Outputs).
- **AdapterIcon**: one adapter's single-colour line icon, drawn from the path data its package
  brings (never markup), or one neutral package outline when it brings none. Used: SiteFlow,
  AdapterCards, Site and Source detail, Set up.
- **SiteFlow**: one site (v27): each source its own box with its own arrow into the Kyubi box,
  each output its own box and arrow out; an arrow is solid while flowing, gilt dashed when
  stale, red dashed with a cross when down; never a shared bus. Each side has its title and a
  few words of state, an empty line and its Add. Picking a box selects it. Takes inbound and
  outbound sides (ends: id, name, kind, icon, state, note), the hub's content, selected. Used:
  Site. (FlowMap stays for Home until Home's v27 pass.) Every box wraps its words and grows in
  height; nothing is cut (a design-system Cypress check feeds long names at 1280x720 and 1366x768).
- **EndList**: the same adapter boxes one under the other, without wires; the picked one marked.
  Used: SiteFlow, Site In and Out tabs.
- **LevelChips**: a schema's levels in order as chips: click to rename in place (the old name
  beside it), × to remove, a dashed "+ Add a level" at the end. Used: Set up (Schema).
- **FixedField**: a form line that cannot be typed into: label above, the value as it stands
  or "not in this version". Used: Set up (This box, Part of, Time zone).
- **Select** (components/Select.tsx, owner 2026-11-25): every select on the screens. The native
  control without its own arrow (appearance none), one Lucide chevron-down in --select-chevron
  inset by the field padding, --select-pad-end kept at the end so the chosen text ends in an
  ellipsis before the chevron; the text field's height, padding, outline and type; focus the
  fields' ring, disabled and a refused choice (`invalid`, tinted through State.tsx) change the
  ground. Takes the select's own props and children (options). No raw <select> or CSS on the
  select element elsewhere (tools/selects.test.ts). Used: Set up (choice, yes/no and duration
  unit fields), Site › Tags (position), Site › Kept (Add a signal), Site › Writes (point),
  Decisions (how it was checked), NamingTable (evidence).
- **TextField**: one labelled text input, label above, the refusal reason under it
  (`role="alert"`, `aria-invalid`). Takes id, label, value, type, placeholder, error. Used:
  Login (token), Set up (site name; later every adapter-declared field).
- **InlineAsk**: one-line input + Ask button scoped to the thing on screen ("Ask to change
  this rule"), and one status line; the draft fills that thing's own editor or field, never
  kept by itself. Used: Model › Schemas, Set up (a field its package lets Kyubi draft); later
  Rules.

## State (best practice, owner 2026-11-18)
- Engine data through one server-state cache (TanStack Query): one cache entry per engine
  question, shared by every part that shows it, refresh and staleness from the engine's
  screen settings, mutations (confirm, correct, sign) update every view that shows the
  changed thing. Not answering clears values (old values are never shown as live).
- Page state in the URL (site, tab, selected node or row, opaque paging cursors) so a view can be reloaded
  and shared; one small context for what does not belong in the URL (theme, Ask open, current fault dismissal). Ask starts closed; those viewer preferences are remembered locally, isolated by browser profile and front-door origin.
  No other global store.
