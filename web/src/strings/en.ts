// Every word the page shows, in plant words. Another language is another file of this shape.
import type { ErrorCode, SourceState } from '../api/types';

const day = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'medium' });
const clock = new Intl.DateTimeFormat(undefined, { timeStyle: 'medium' });
const counted = new Intl.NumberFormat();

// Age steps, named so the numbers say what they are.
const SECOND_MS = 1000;
const MINUTE_S = 60;
const HOUR_S = 3600;
const DAY_S = 86_400;

const count = (n: number) => counted.format(n);
// Times people read in a sentence: 24-hour, no seconds (owner 2026-11-19). Evidence times
// (readings, gaps) keep their seconds through `when`.
const shortClock = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
const shortDay = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
// Binary byte magnitudes, the immutable representation of the storage measurements.
const BYTE_STEP = 1024;
const BYTE_UNITS = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
const byteNumber = new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 });
function bytes(value: number): string {
  let unit = 0, amount = value;
  while (amount >= BYTE_STEP && unit + 1 < BYTE_UNITS.length) { amount /= BYTE_STEP; unit += 1; }
  return `${byteNumber.format(amount)} ${BYTE_UNITS[unit] ?? 'B'}`;
}
const plural = (n: number, singular: string, many: string) => `${count(n)} ${n === 1 ? singular : many}`;

/** How old something is, in the largest whole unit: "4 s", "3 min", "2 h", "5 d". */
function age(ms: number): string {
  const s = Math.max(0, Math.floor(ms / SECOND_MS));
  if (s < MINUTE_S) {
    return `${count(s)} s`;
  }
  if (s < HOUR_S) {
    return `${count(Math.floor(s / MINUTE_S))} min`;
  }
  if (s < DAY_S) {
    return `${count(Math.floor(s / HOUR_S))} h`;
  }
  return `${count(Math.floor(s / DAY_S))} d`;
}

/** A time as the clock alone when it is today, with the date otherwise. */
function when(at: number, now: number): string {
  return new Date(at).toDateString() === new Date(now).toDateString() ? clock.format(at) : day.format(at);
}

export const en = {
  shortWhen: (at: number) => shortClock.format(at),
  /** A time in a sentence: the clock alone today, with the day otherwise; 24-hour, no seconds. */
  at24: (at: number, now: number) => (new Date(at).toDateString() === new Date(now).toDateString() ? shortClock : shortDay).format(at),
  r3: {
    namingReviews: (n: number) => `${plural(n, 'naming review', 'naming reviews')} awaiting attention; signatures are not available in this version.`,
    rightChevron: '\u203a', downChevron: '\u2304', fault: 'Fault.', colon: ': ', stoppedAt: (name: string) => `${name} stopped`, at: (time: string) => `at ${time}`,
    connected: (n: number) => `${count(n)} connected`, retry: 'Try again', seeImpact: 'See the impact', hideFault: 'Hide this fault until it changes', closeAsk: 'Hide Ask', lastKnown: 'Values are last known, not live.',
    more: (more: number, faults: number, warnings: number) => `Show ${count(more)} more: ${plural(faults, 'fault', 'faults')}, ${plural(warnings, 'warning', 'warnings')}`,
    askIntro: 'You can ask about this page. Answers and proposals are not available in this version.',
    questions: { Home: ['What depends on this site?', 'Which systems need attention?'], Sources: ['Why is this source stopped?', 'Which tags have no name yet?', 'Add a source'], Model: ['What does this machine measure?', 'Where do these readings go?', 'Add context from a drawing'] } satisfies Record<string, readonly string[]>,
    generalQuestions: ['What can I do on this page?'],
    affectedState: 'Affected', siteDetail: (purpose: string, fault: string | null, at: number | null) => `${purpose}${fault === null ? '' : `. ${fault} stopped${at === null ? '' : ` at ${shortClock.format(at)}`}`}`,
    pickSite: 'Pick any site or shared system to see what depends on it.', whatShare: 'What they share', broken: 'Broken', late: 'Late',
    openSite: (site: string) => `Open ${site}`, approvals: 'Open approvals', site: 'Site', item: 'Item', origin: 'Origin', review: 'Review', mappingOrigin: 'Stored naming proposals',
    affected: (name: string, reason: string) => `${name} is affected: ${reason}.`, dependencies: 'Systems this site depends on',
    sourcesStopped: (n: number, stopped: number) => `${count(n)}, ${count(stopped)} stopped`,
    nothingSince: (time: string) => `Nothing read since ${time}`, replaceHelp: 'Replacing a reviewed connection is not available in this version.',
    modelSub: (site: string) => `${site} as built: its machines, what they measure, how they connect, and what each type means. Change anything by asking; it waits in Approvals.`,
    machines: (n: number, places: number) => `${plural(n, 'machine', 'machines')} in ${plural(places, 'place', 'places')}`,
    noPlace: 'Place not declared', noType: 'Type not declared', noSchema: 'Schema not declared', typeFrom: (type: string, place: string, schema: string) => `A ${type}, ${place}. Type from ${schema}.`,
    leaves: 'How it leaves Kyubi', requirementsMissing: 'No must-have statement is declared for this type.', drawingMissing: 'Adding a drawing is not available in this version.',
  },
  product: 'Kyubi',
  r2: {
    unnamedSite: 'Site not named', siteSetup: 'Set the site identity and purpose in screens.toml.',
    sourcesTitle: (site: string) => `${site} sources`, allSites: 'All sites', breadcrumb: (place: string) => `All sites > ${place}`, siteScope: 'Site',
    summary: (sources: number, stopped: number) => `${plural(sources, 'source', 'sources')}, ${count(stopped)} stopped.`,
    writes: 'Writes never come from here: they go through the command gateway and need a second signer.',
    install: 'Install an adapter', addSource: 'Add a source', addDrawing: 'Add a drawing', replace: 'Replace', reviewed: 'Reviewed.',
    commandHelp: 'Command help', close: 'Close', installHelp: 'Install a reviewed adapter package', sourceHelp: 'Prepare a source connection',
    missing: (n: number) => `Missing, ${count(n)}`, profileMissing: 'No reviewed package is recorded.', addressMissing: 'No physical address declared.',
    sourceSubtitle: (tags: number, adapter: string) => `${plural(tags, 'tag', 'tags')}, read with ${adapter}`,
    outputSubtitle: (format: string, where: string) => `Sends with ${format}, ${where}`,
    runtimes: 'Runtimes', named: 'Tags named', assets: 'Assets', locally: 'Stored locally', uplink: 'Uplink', notSetUp: 'Not set up',
    unmeasured: 'Not measured yet', noQuota: 'Volume capacity, not a WAL quota', storage: (used: number, capacity: number) => `${bytes(used)} of ${bytes(capacity)}`,
    discovery: 'New device found', discoveryMissing: 'Device discovery is not available in this version.', found: 'Found, not read', askSource: 'Add a source with Ask',
    network: 'Listening range', noKind: 'Not classified', noUnit: 'No unit set', partOf: 'Part of', measures: (n: number) => plural(n, 'measure', 'measures'),
    siteSummary: (_sources: number, faults: number, warnings: number) => `${plural(1, 'site', 'sites')}. ${plural(faults, 'fault', 'faults')}, ${plural(warnings, 'warning', 'warnings')}. Signatures waiting: not available in this version.`,
    sites: 'Sites', siteColumns: { site: 'Site', sources: 'Sources', outputs: 'Outputs', signatures: 'Signatures', state: 'State' },
    affected: 'Affected now', needs: 'Needs', reaches: 'Also reaches', noFault: 'No fault reported.', crossSite: 'Other sites are not available in this version.',
    shared: 'What they share', edge: 'Kyubi edge', sources: 'Sources', outputs: 'Outputs', flow: 'Data flow',
    notSetup: 'Not set up', testing: 'In testing', stopped: 'Stopped', late: 'Late', healthy: 'Working', sending: 'Sending',
    faultTitle: 'A connection needs attention', more: (n: number) => `Show ${count(n)} more`, openSource: 'Open source', openOutputs: 'See outputs',
    routing: 'Known outputs of this collector; effects beyond it are not established.', oldView: 'This view is not live: its observations are old.',
    flowEmpty: 'No connections to show.', link: (from: string, to: string, state: string) => `${from} to ${to}: ${state}`, links: 'Connections in this picture',
    flowStates: { ok: 'Working', warning: 'Needs attention', stopped: 'Stopped', not_set_up: 'Not set up', testing: 'In testing' },
    linkStates: { ok: 'Working', broken: 'Broken', late: 'Late', testing: 'In testing' }, brokenMark: '\u00d7',
    askMissing: 'Ask is not set up here', beside: (screen: string) => `Beside you on ${screen}`, askInput: 'Ask about this screen', send: 'Send', newAsk: 'New',
    rolesMissing: 'Roles are not set up here', dark: 'Dark', light: 'Light', lastKnown: 'Last observed', loadMore: 'More items are outside this page.',
  },
  absent: 'Not set',
  unavailable: 'Not available in this version.',
  viewingAs: 'Viewing as',
  viewer: {
    unknown: 'Not known yet',
    you: (person: string | null, role: string) => `${person ?? 'No login'}, ${role}`,
    other: (role: string) => `${role} (needs its own login)`,
  },
  ask: 'Ask',
  nav: {
    label: 'Main',
    home: 'Home',
    sources: 'Sources',
    approvals: 'Approvals',
    rules: 'Rules',
    model: 'Model',
    outputs: 'Outputs',
    settings: 'Settings',
    setup: 'Set up a site',
  },
  setup: {
    newSite: 'New site',
    title: (site: string) => `Set up ${site}`,
    unnamed: 'a new site',
    close: 'Close',
    closeName: 'Close set-up; Kyubi keeps what you chose',
    steps: 'Set-up steps',
    step: { name: 'Name', schema: 'Schema', sources: 'Sources', tags: 'Tag names', outputs: 'Outputs', sign: 'Check and sign' },
    missing: { name: 'type the site’s name', schema: 'pick a schema', sources: 'add a source and test it', tags: 'confirm the tag names', outputs: 'add an output', sign: 'check each line, then sign' },
    guide: { name: 'What is this site called?', schema: 'Choose the schema where this site’s context is stored.', sources: 'Add each source and test it.', tags: 'Confirm the names Kyubi suggests.', outputs: 'Choose where readings are sent.', sign: 'Check what you chose, then sign.' },
    why: 'Why this step',
    reason: { name: 'The name is how people and reports refer to this site. It is the only thing this step asks.', schema: 'The schema is where the site’s context is kept: its levels from enterprise down to machine, the machine types, and what each one measures. Sites on the same schema can be compared and asked the same questions.', sources: 'Each source is read through an adapter. Kyubi runs on a computer on the plant network, next to the PLCs.', tags: 'A name links a raw tag to a machine and a measure. Tags with no name are still read and stored.', outputs: 'Each destination gets an adapter that sends. Sending keeps working if the link drops.', sign: 'Signing records you as the person who chose this setup. Nothing runs until you sign.' },
    done: 'done', tick: '\u2713',
    open: (step: string, value: string) => `${step}: ${value}. Change`,
    next: (what: string) => `Next: ${what}`,
    ready: 'Ready to go on',
    siteName: 'Site name', example: 'e.g. Cork packaging',
    back: 'Back',
    go: 'Continue',
    sign: 'Sign and start',
    saving: 'Saving…',
    kept: (by: string, at: string) => `Kept by Kyubi until signed; Close keeps it. Last changed by ${by}, ${at}.`,
    notKept: 'Kyubi keeps each step when you continue, and Close keeps it; nothing runs until you sign.',
    badName: 'Use one line of plain text, no longer than Kyubi allows.',
    badValue: 'Kyubi cannot keep this as it stands.',
    schemas: 'Schemas Kyubi has',
    noSchemas: 'No schema folder is set for this Kyubi, so there is nothing to choose. Set [context] directory in channels.toml.',
    inUse: 'In use here',
    noLevels: 'No levels: each value keeps its source address.',
    levelJoin: ' \u203a ',
    named: 'How a value is named',
    upload: 'Upload a schema',
    uploadMissing: 'Uploading your own schema and comparing it with a standard is not available in this version.',
    conflict: 'Someone changed this set-up since you opened it. It has been loaded again; look at it before you go on.',
    template: 'Start from a template',
    templateMissing: 'Starting from a saved template is not available in this version.',
    ask: 'Ask instead',
    askMissing: 'Setting up a site by describing it to Ask is not available in this version.',
    toForm: 'Back to the steps',
  },
  notInVersion: {
    title: 'Not in this version',
    body: 'This screen comes later. Home, Sources and Model work now.',
  },
  login: {
    title: 'Log in to Kyubi',
    explain: 'Enter the front door token that was set for you when Kyubi was started on this computer.',
    token: 'Front door token',
    submit: 'Log in',
    checking: 'Checking…',
    refused: 'That token was not accepted. Check it and try again.',
    logout: 'Log out',
  },
  unreachable: {
    title: 'Kyubi is not answering',
    body: 'Kyubi may have stopped, or this computer lost its connection to it. Nothing on this page is live until it answers again.',
    panel: 'No answer from Kyubi, so nothing is shown here.',
    since: (at: number, now: number) => `Last answer at ${when(at, now)}.`,
  },
  loading: 'Loading…',
  refused: {
    unauthorized: 'Your login is no longer accepted. Log in again.',
    forbidden: 'Your role does not allow this.',
    try_later: 'Kyubi is busy. Try again in a moment.',
    timeout: 'Kyubi did not answer in time. Nothing was confirmed; look again before retrying.',
    budget: 'That is more than Kyubi shows at once.',
    invalid_request: 'Kyubi cannot accept this as it stands.',
    unknown_review: 'This change was not reviewed, or the review ran out. Start again.',
    conflict: 'Someone changed the mapping since you opened this. The list has been loaded again; look at it before you confirm.',
    approval_required: 'This needs a separate approval.',
    expired: 'This has expired.',
    not_found: 'That tag is not in the mapping any more.',
    unsupported: 'This is not available in this version.',
    unavailable: 'Kyubi cannot read this right now.',
    audit_unavailable: 'Kyubi could not record the change, so it did not make it.',
  } satisfies Record<ErrorCode, string>,
  count,
  list: (items: readonly string[]) => items.join(' · '),
  cell: (column: string, value: string) => `${column}: ${value}`,
  when,
  /** A moment with its age, for every time on a screen. */
  age: {
    ago: (ms: number) => `${age(ms)} ago`,
    stale: 'Old',
    staleFor: (ms: number) => `No newer value for ${age(ms)}`,
  },
  quantity: {
    noUnit: 'no unit',
    noValue: 'no value',
  },
  pager: {
    label: (what: string) => `Pages of ${what}`,
    range: (from: number, to: number, total: number) => `${count(from)}–${count(to)} of ${count(total)}`,
    previous: 'Previous page',
    next: 'Next page',
  },
  home: {
    title: 'Home',
    site: 'This site',
    map: 'How the sites connect',
    signatures: 'Waiting for your signature',
    stopped: 'Sources need attention',
    impact: 'What this reaches',
    impactUnknown: 'Impact beyond this source is not available in this version.',
    outputs: (n: number) => `${count(n)} outputs observed`,
    noOutputs: 'No output has reported status yet.',
    sources: 'Sources',
    sourcesSummary: (reading: number, all: number) => `${count(reading)} of ${plural(all, 'source', 'sources')} reading`,
    notReading: 'Not reading',
    attention: 'Needs you',
    unsure: (n: number) => `${plural(n, 'tag', 'tags')} Kyubi is not sure of`,
    review: 'Review them in Model',
    allSure: 'Every tag is mapped or answered.',
    noSources: 'No sources are reporting yet. Start Kyubi with a connection configured, then wait one refresh.',
    goSources: 'See sources',
  },
  sources: {
    title: 'Sources',
    sub: 'Each connection, whether it is reading, and the latest reading of every point.',
    connections: 'Sources',
    tabs: { systems: 'Systems', schema: 'Schema', documents: 'Documents', missing: 'Missing' },
    sections: 'Sources sections',
    flow: 'Data flow',
    edge: 'Kyubi edge',
    inputs: 'Sources',
    outputs: 'Outputs',
    noOutputs: 'No output has reported status yet.',
    sealed: (n: number) => `${count(n)} readings sealed`,
    gaps: (n: number) => `${count(n)} gaps sealed`,
    backlog: (n: number) => `${count(n)} records to send`,
    business: 'Business fields',
    adapters: 'Reading adapters',
    oldValues: 'Every reading on this page is old. Values below are last known, not live.',
    oldStatus: 'Source status is old. Connection states below are last known, not live.',
    expand: (source: string) => `Readings from ${source}`,
    pageScope: 'Reading pages cover all sources; only this source is shown here.',
    sourcePageEmpty: 'No readings for this source on this page. Use Next page to continue.',
    empty: 'No source is reporting. Kyubi writes its status every few seconds while it runs; if this stays empty, check that a connection is configured and enabled.',
    sampled: 'Status from',
    notShown: (n: number) => `${plural(n, 'more source', 'more sources')} not shown.`,
    columns: { source: 'Source', profile: 'Profile', state: 'State', cause: 'Cause', since: 'Down since', last: 'Last reading', received: 'Readings' },
    state: {
      up: 'Reading',
      stale: 'No new readings',
      retrying: 'Fault',
      stopped: 'Fault',
      unknown: 'Unknown',
    } satisfies Record<SourceState, string>,
    nextTry: (at: number, now: number) => `Next try at ${when(at, now)}`,
    never: 'None yet',
    readings: 'Latest readings',
    readingsEmpty: 'No readings yet. They appear here as soon as a source delivers one.',
    notTracked: (n: number) => `${count(n)} readings from points beyond the configured limit are not shown.`,
    readingColumns: { point: 'Tag', meaning: 'Meaning', value: 'Value', quality: 'Quality', at: 'Time' },
    noMeaning: 'Not mapped yet',
    noQuality: 'No quality from source',
    gap: (cause: string) => `No data (${cause})`,
    gapSince: 'Last value',
  },
  model: {
    title: 'Model',
    sub: 'The plant described by confirmed names.',
    tabs: { plant: 'Plant', ontology: 'Ontology', drawings: 'From drawings', naming: 'Needs naming' },
    sections: 'Model sections',
    namingTab: (n: number) => `Needs naming (${count(n)})`,
    select: (name: string) => `Select ${name}`,
    selectMachine: 'Select a machine in the plant to see its measures.',
    relations: 'Relations',
    context: 'Context',
    measures: 'Measures',
    measuresMissing: 'Structured measures and their reading bindings are not available in this version. Confirmed names are shown below.',
    measureColumns: { measure: 'Measure', kind: 'Kind', unit: 'Unit', tag: 'Bound tag', from: 'From', now: 'Now with age' },
    childCount: (n: number) => `${count(n)} children`,
    group: (n: number) => `${count(n)} tags look alike`,
    groupScope: (n: number) => `${count(n)} shown on this page. The guess below is one example; Kyubi checks the whole group before confirming.`,
    reviewEach: 'Review one by one',
    nextTag: 'Next tag',
    tree: 'Plant',
    treeEmpty: 'Nothing is mapped yet. Confirm tags in the list and they appear here.',
    treeMore: 'More items here than one page shows.',
    unmapped: (no: number, unsure: number, missing: number) =>
      `Not in the plant: ${count(unsure)} not sure, ${count(no)} answered No, ${count(missing)} not in the mapping.`,
    open: (label: string) => `Open ${label}`,
    close: (label: string) => `Close ${label}`,
    unsure: 'Tags Kyubi is not sure of',
    unsurePages: 'tags',
    unsureEmpty: 'Kyubi is sure of every tag it has seen. New tags appear here when a source finds them.',
    guess: 'Kyubi’s guess',
    noGuess: 'No guess',
    confidence: 'Confidence',
    reason: 'Why',
    needs: 'Missing',
    confirm: 'Confirm',
    correct: 'Correct',
    confirmAlike: (n: number) => `Confirm this and ${count(n)} like it`,
    correcting: (name: string) => `Correct ${name}`,
    saveCorrection: 'Confirm with these values',
    cancel: 'Cancel',
    working: 'Recording the change…',
    done: 'Recorded in the mapping history.',
    sureTitle: (name: string) => `Confirm ${name}?`,
    sureAlike: (name: string, n: number) => `Confirm ${name} and ${plural(n, 'tag', 'tags')} like it?`,
    sureBody: 'This is recorded in the mapping history, exactly as an import of the workbook.',
    words: 'Words the dictionary does not know',
    wordsEmpty: 'Every word in the mapping is in the dictionary.',
    wordsMore: 'More words than one page shows.',
    wordIn: (column: string) => `in ${column}`,
  },
};

export type Strings = typeof en;
