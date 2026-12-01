// The engine API's shapes (crates/kyubi-engine-api/src/views.rs and types.rs). The Rust test
// `web_contract_samples_match` writes api/contract.json from the Rust types and
// api/decode.test.ts reads it through these decoders, so the two cannot drift.

export type ErrorCode =
  | 'unauthorized'
  | 'forbidden'
  | 'try_later'
  | 'timeout'
  | 'budget'
  | 'invalid_request'
  | 'unknown_review'
  | 'conflict'
  | 'approval_required'
  | 'expired'
  | 'not_found'
  | 'unsupported'
  | 'unavailable'
  | 'audit_unavailable'
  /** Refused for a stated reason: the engine says its code and one plain sentence. */
  | 'refused';

export interface ScreenSettings {
  readonly refresh_ms: number;
  readonly page_items: number;
  readonly stale_after_ms: number;
  /** How long a page waits for one change's job before it says the change did not finish. */
  readonly change_wait_ms: number;
  /** Values a name-position card shows before "Show all". */
  readonly card_values: number;
  /** Calls this page may have in flight at once: the door's per-caller limit. */
  readonly calls_at_once: number;
  /** How long a new fault's notice stays in the top bar before it folds into the bell. */
  readonly notice_ms: number;
  /** Tags placed at once above which the person confirms how many (Site › Tags). */
  readonly confirm_tags: number;
}

export type SourceState = 'up' | 'stale' | 'retrying' | 'stopped' | 'unknown';

export interface SourceView {
  readonly profile: ConnectionView | null;
  readonly source: string;
  readonly state: SourceState;
  readonly cause: string | null;
  readonly down_since_ms: number | null;
  readonly last_received_ms: number | null;
  readonly next_try_ms: number | null;
  readonly received: number;
}

export interface SourcesView {
  readonly overview: SiteOverview;
  readonly at_ms: number;
  readonly sampled_ms: number | null;
  readonly sources: readonly SourceView[];
  readonly not_shown: number;
}

export interface Page<T> {
  readonly items: readonly T[];
  readonly next: string | null;
}

export interface GapView {
  readonly cause: string;
  readonly last_seen_ms: number;
}

export interface ReadingView {
  readonly source: string | null;
  /** The point's exact address at its source: with `source`, the signal a trend asks for. */
  readonly address: string | null;
  readonly point: string;
  readonly meaning: string | null;
  readonly value: string | null;
  readonly unit: string | null;
  readonly quality: string | null;
  readonly at_ms: number | null;
  readonly gap: GapView | null;
  /** The tag's name is not confirmed now; its readings are kept all the same. */
  readonly unconfirmed: boolean;
  /** The source's own name in parts, split where the engine says its names split. */
  readonly parts: readonly string[];
}

/** One signal a trend asks for, by exact source identity and address. */
export interface SignalRef {
  readonly source: string;
  readonly address: string;
}

/** One bucket: start time, min, max, average, last and count of readings. */
export type TrendBucket = readonly [start_ms: number, min: number, max: number, avg: number, last: number, count: number];

export interface TrendSeries {
  readonly signal: SignalRef;
  readonly width_ms: number;
  /** Buckets holding readings, oldest first; a missing bucket is a gap. */
  readonly buckets: readonly TrendBucket[];
}

export interface TrendView {
  readonly series: readonly TrendSeries[];
}

export interface TrendQuery {
  readonly signals: readonly SignalRef[];
  readonly from_ms: number;
  readonly to_ms: number;
  readonly points: number;
}

export interface ReplayView {
  readonly read: number;
  readonly of: number;
}

export interface ReadingsView {
  readonly total: number;
  readonly not_tracked: number;
  readonly page: Page<ReadingView>;
  /** Still reading the log back after a start; no reading is shown until it is current. */
  readonly replaying: ReplayView | null;
}

export interface PlantNode {
  readonly measures: number;
  readonly id: string;
  readonly level: string | null;
  readonly label: string;
  readonly class: string | null;
  readonly children: number;
}

export interface Unmapped {
  readonly declined: number;
  readonly not_sure: number;
  readonly not_in_mapping: number;
}

export interface PlantView {
  readonly view: string;
  readonly unmapped: Unmapped;
  readonly page: Page<PlantNode>;
}

export interface TagRef {
  readonly device: string;
  readonly address: string;
}

export interface CellView {
  readonly column: string;
  readonly value: string;
}

export interface ColumnView {
  readonly column: string;
  readonly header: string;
}

export interface UnsureTag {
  readonly cohort: TagRef;
  readonly tag: TagRef;
  readonly name: string;
  readonly guess: readonly CellView[];
  readonly confidence: string;
  readonly reason: string;
  readonly look_alikes: number;
  readonly problems: readonly string[];
  readonly state: NameState;
  /** The machine the tag belongs to (known or proposed); empty when neither. */
  readonly machine: string;
  readonly proposed: string;
  /** Why there is no proposal, a stable code; empty when there is one. */
  readonly unknown: string;
  /** What a person could do so behaviour can answer; Kyubi never does it itself. */
  readonly ask: string;
  readonly questions: readonly string[];
  readonly shifted_at_ms: number | null;
  /** The part of the name the naming pattern does not place yet; empty when all are placed. */
  readonly unmatched: string;
  /** The levels the pattern still lacks for this tag, as the schema labels them. */
  readonly missing: readonly string[];
}

export type NameState = 'unknown' | 'proposed' | 'confirmed' | 'to_reconfirm' | 'rejected';

/** One way a name can be confirmed. */
export interface EvidenceKind {
  readonly id: string;
  readonly label: string;
  /** Accepted only when the tag moved after the person was asked. */
  readonly needs_shift: boolean;
}

export interface UnsureView {
  readonly view: string;
  readonly columns: readonly ColumnView[];
  /** Strongest first; empty when a confirmation needs none. */
  readonly evidence: readonly EvidenceKind[];
  readonly total: number;
  readonly page: Page<UnsureTag>;
}

export interface UnknownWord {
  readonly column: string;
  readonly word: string;
}

export interface Review {
  readonly digest: string;
  readonly expires_at_ms: number;
  readonly approval_required: boolean;
  /** What the person signs with their security key to apply it; none when nothing is signed. */
  readonly signing?: Signing | null;
}

export interface JobHandle {
  readonly id: string;
}

/** Where a rule draft from Ask is. */
export type AskState = 'drafting' | 'ready' | 'failed' | 'kept';

/** A rule draft from Ask: the asked sentence, the cards known so far, then checked or why not. */
export interface AskDraftView {
  readonly sentence: string;
  readonly state: AskState;
  readonly for_each: string | null;
  readonly when: string | null;
  readonly only_if: string | null;
  readonly then: string | null;
  readonly assumptions: readonly string[];
  readonly id: string | null;
  readonly provider: string | null;
  readonly elapsed_ms: number;
  readonly problem: string | null;
}

export type Progress =
  | { readonly state: 'queued' }
  | { readonly state: 'running'; readonly completed: number; readonly total: number | null }
  | { readonly state: 'complete' }
  | { readonly state: 'failed'; readonly error: ErrorCode; readonly reason?: string };

export type MappingEdit =
  | { readonly edit: 'confirm'; readonly tag: TagRef; readonly evidence?: string; readonly asked_at_ms?: number }
  | { readonly edit: 'correct'; readonly tag: TagRef; readonly cells: Readonly<Record<string, string>>; readonly evidence?: string }
  | { readonly edit: 'confirm_look_alikes'; readonly tag: TagRef; readonly evidence?: string }
  | { readonly edit: 'confirm_sure'; readonly machine: string; readonly evidence?: string }
  /** Set one machine's kind: every tag of it gets it, confirmed; it reaches every output. */
  | { readonly edit: 'set_kind'; readonly machine: string; readonly kind: string; readonly evidence?: string }
  | { readonly edit: 'reject'; readonly tag: TagRef; readonly reason: string }
  | { readonly edit: 'maintenance'; readonly machine: string }
  /** Every tag of one group exactly as the view showed it; with fix_past_from, outputs are corrected from then. */
  | { readonly edit: 'confirm_group'; readonly key: string; readonly count: number; readonly digest: string; readonly evidence?: string; readonly fix_past_from?: number }
  /** Place tags by the naming pattern as one group: no tags = every waiting tag that fits (count and digest as shown); cells = one place for all. */
  | { readonly edit: 'place'; readonly fix_past_from?: number; readonly pattern: NamePattern; readonly tags: readonly TagRef[]; readonly count: number; readonly digest: string; readonly cells: Readonly<Record<string, string>>; readonly evidence?: string }
  /** Undo a placing: the tags wait again. */
  | { readonly edit: 'unplace'; readonly tags: readonly TagRef[] };

export type GroupBy = 'sure' | 'pattern' | 'machine';

export interface NamePreview { readonly tag: TagRef; readonly name: string; readonly proposed: string }

/** Tags confirmed in one step; key, count and digest go back with the confirmation. */
export interface NameGroup {
  readonly key: string;
  readonly by: GroupBy;
  readonly label: string;
  readonly proposed: string;
  readonly count: number;
  readonly preview: readonly NamePreview[];
  readonly digest: string;
}

export interface UnknownName { readonly missing?: readonly string[]; readonly tag: TagRef; readonly name: string; readonly machine: string; readonly machine_tags: number; readonly reason: string }

export interface NameGroupsView {
  readonly view: string;
  readonly sure_at_percent: number;
  readonly sure: NameGroup;
  readonly likely: readonly NameGroup[];
  readonly likely_not_shown: number;
  readonly unknown: readonly UnknownName[];
  readonly unknown_total: number;
}

export interface PageRequest {
  readonly after: string | null;
  readonly limit: number;
}

export type LookQuery =
  | { readonly operation: 'status' }
  | { readonly operation: 'learning' }
  | { readonly operation: 'screens' }
  | { readonly operation: 'sources' }
  | ({ readonly operation: 'machines' } & PageRequest)
  | ({ readonly operation: 'measures'; readonly parent: string } & PageRequest)
  | { readonly operation: 'relationships'; readonly machine: string }
  | { readonly operation: 'kind_proposals' }
  | { readonly operation: 'link_proposals' }
  | { readonly operation: 'link_draft'; readonly sentence: string }
  | { readonly operation: 'rule_moment'; readonly from_ms: number; readonly to_ms: number }
  | ({ readonly operation: 'readings'; readonly source: string | null } & PageRequest)
  | ({ readonly operation: 'plant'; readonly parent: string | null } & PageRequest)
  | ({ readonly operation: 'unsure' } & PageRequest)
  | ({ readonly operation: 'tag_pattern'; readonly pattern: NamePattern | null; readonly show: TagShow; readonly search: string | null } & PageRequest)
  | { readonly operation: 'syntax_check'; readonly text: string; readonly context: SyntaxContext; readonly cursor: number }
  | { readonly operation: 'name_groups'; readonly limit: number }
  | ({ readonly operation: 'unknown_words' } & PageRequest)
  | { readonly operation: 'setup_draft' }
  | { readonly operation: 'viewer' }
  | { readonly operation: 'setup_choices' }
  | { readonly operation: 'plant_knowledge' }
  | { readonly operation: 'connect_system'; readonly direction: Direction; readonly category: string | null; readonly transport: string | null; readonly profile: string | null }
  | { readonly operation: 'schema_preview'; readonly pack: string; readonly levels: readonly string[] | null; readonly site: string | null }
  | { readonly operation: 'schema_check'; readonly text: string }
  | { readonly operation: 'flows' }
  | { readonly operation: 'kept' }
  | { readonly operation: 'writes' }
  | { readonly operation: 'documents'; readonly search: string | null; readonly limit: number }
  | { readonly operation: 'machine_kind_proposals'; readonly limit: number }
  | { readonly operation: 'document_file'; readonly version: string; readonly search: string | null; readonly after: number; readonly limit: number }
  | { readonly operation: 'document_drawing'; readonly version: string }
  | ({ readonly operation: 'trend' } & TrendQuery)
  | { readonly operation: 'rules' }
  | { readonly operation: 'rule'; readonly id: string }
  | { readonly operation: 'schemas' }
  | ({ readonly operation: 'schema'; readonly id: string } & PageRequest)
  | { readonly operation: 'signal_names'; readonly signal: SignalRef }
  | { readonly operation: 'ask_setup' }
  | { readonly operation: 'packages' }
  | { readonly operation: 'language_packs' }
  | { readonly operation: 'words'; readonly after: number | null; readonly limit: number; readonly known: string | null }
  | ({ readonly operation: 'language_terms' } & LanguageTermsQuery)
  | { readonly operation: 'language_term'; readonly language: string; readonly id: number }
  | { readonly operation: 'output_contracts' }
  | { readonly operation: 'source_contracts' }
  | { readonly operation: 'output_arrived'; readonly output: string; readonly after?: string }
  | { readonly operation: 'output_preview'; readonly output: string; readonly lines: readonly PreviewLine[] }
  | { readonly operation: 'source_came_in'; readonly source: string };

/** A schema's structure and one sample signal as published, from the engine's real encoder. */
export interface SchemaPreview {
  readonly pack: string;
  readonly tree: { readonly levels: readonly string[]; readonly machine_types: readonly string[] };
  /** `lead`: the message's keys a person reads first, in order; the rest are shown folded. */
  readonly sample: { readonly topic: string; readonly payload: string; readonly lead: readonly string[] };
}

/** A level of a schema the site gives one value for: its field and the pack's words for it. */
export interface SiteLevelChoice { readonly field: string; readonly label: string; readonly required: boolean }

export interface SchemaChoice {
  readonly id: string;
  /** The pack's own card: its name, one line, icon; recommended packs come first. */
  readonly title: string;
  readonly line: string;
  readonly icon: readonly string[];
  readonly recommended: boolean;
  /** Machine types a site starts with under it. */
  readonly machine_types: readonly string[];
  /** What each of those machine types measures, from the pack's card. */
  readonly measures: Readonly<Record<string, readonly string[]>>;
  readonly levels: readonly string[];
  /** The levels the site gives one value for, not each tag: asked in set-up. */
  readonly site_levels: readonly SiteLevelChoice[];
  readonly example: string;
  /** The catalogue category the pack files itself under (pack data). */
  readonly category: string;
  readonly in_use: boolean;
}

export type Direction = 'in' | 'out';

/** A package-declared setting kind; `reference` is a secret kept in Kyubi's store. */
export type FieldKind =
  | { readonly type: 'text' }
  | { readonly type: 'endpoint' }
  | { readonly type: 'unsigned'; readonly min: number; readonly max: number; readonly unit: string }
  | { readonly type: 'decimal'; readonly min: number; readonly max: number; readonly unit: string }
  | { readonly type: 'boolean' }
  | { readonly type: 'choice'; readonly options: readonly { readonly value: string; readonly label: string }[] }
  | { readonly type: 'list'; readonly element: 'string' | 'object'; readonly unique: boolean }
  | { readonly type: 'reference' };

export interface SetupField {
  readonly id: string;
  readonly label: string;
  readonly help: string;
  readonly required: boolean;
  readonly max_bytes: number;
  readonly kind: FieldKind;
  readonly default: string | null;
  /** Kyubi may draft this value from a sentence: what the value is. */
  readonly draft: string | null;
  /** Shown first where a person sets the connection up; the rest fold under Advanced. Settled by
   * the engine (the package's mark, else required with no default). */
  readonly essential: boolean | null;
}

/** A package's own picture (path data on a 16 grid, checked by the engine) and its tags. */
export interface Presentation { readonly icon: readonly string[]; readonly tags: readonly string[] }

export interface AdapterChoice {
  readonly direction: Direction;
  readonly id: string;
  readonly version: string;
  readonly setup: { readonly label: string; readonly description: string; readonly fields: readonly SetupField[] };
  readonly presentation: Presentation | null;
}

/** A site template (pack): what it starts a site with. Sample names are examples only. */
export interface TemplateChoice {
  readonly id: string;
  readonly label: string;
  readonly description: string;
  readonly card: Presentation | null;
  readonly schema: string | null;
  readonly machine_kinds: readonly { readonly name: string; readonly measures: readonly string[] }[];
  readonly sources: readonly string[];
  readonly outputs: readonly string[];
  readonly rules: readonly { readonly name: string; readonly sentence: string }[];
  readonly stack: readonly string[];
  readonly samples: readonly string[];
}

export interface SetupChoices {
  readonly schemas: readonly SchemaChoice[];
  readonly adapters: readonly AdapterChoice[];
  readonly collector: string | null;
  readonly templates: readonly TemplateChoice[];
}

export interface FoundPoint {
  readonly channel: { readonly address: string; readonly encoding: string };
  readonly name: string | null;
  readonly group: string | null;
  /** The folders it was found under, outermost first. */
  readonly path: readonly string[];
  /** The source's labelled facts about it; `latest` is its newest value. */
  readonly details: Readonly<Record<string, string>>;
}

export interface DraftTest {
  readonly at_ms: number;
  readonly ok: boolean;
  readonly cause: string | null;
  /** The field the cause is about, when known. */
  readonly field: string | null;
  /** The newest readings the test saw, newest first; never collected. */
  readonly preview: readonly SeenReading[];
}

export interface SeenReading { readonly address: string; readonly value: string; readonly at_ms: number }

export interface DraftConnection {
  readonly id: string;
  readonly adapter: string;
  readonly version: string;
  readonly values: Readonly<Record<string, string>>;
  readonly secrets: Readonly<Record<string, DraftChange>>;
  readonly points: readonly string[];
  readonly found: readonly FoundPoint[];
  readonly test: DraftTest | null;
  /** A configured connection being changed: signing replaces it. */
  readonly replaces: boolean;
  /** Uploaded certificate or key files, by field: what each certifies and until when. */
  readonly certificates: Readonly<Record<string, DraftCertificate>>;
}

/** A certificate (or key: no subject, no end) a person uploaded; the engine keeps the file. */
export interface DraftCertificate { readonly subject: string; readonly not_after_ms: number | null; readonly by: string; readonly at_ms: number; /** The file's name as picked, when sent. */ readonly name: string | null }

/** Who is asking, as the door identified them, and every role it knows. */
export interface ViewerView {
  readonly person: string | null;
  readonly role: string | null;
  readonly roles: readonly string[];
}

/** Who changed a draft last, and when by the engine's clock. */
export interface DraftChange {
  readonly by: string;
  readonly at_ms: number;
}

/** What a person has chosen so far for the site being set up, held by the engine. */
export interface SetupDraft {
  readonly site_name: string | null;
  readonly schema: string | null;
  /** The site's one value for each such level, by field. */
  readonly site_levels: Readonly<Record<string, string>>;
  readonly template: string | null;
  readonly stack: readonly string[];
  readonly sources: readonly DraftConnection[];
  readonly outputs: readonly DraftConnection[];
  readonly parts: Readonly<Record<string, DraftChange>>;
  readonly signed: { readonly by: string; readonly at_ms: number; readonly ok: boolean; readonly cause: string | null } | null;
  readonly changed: DraftChange | null;
}

export interface SetupActiveConnection {
  readonly values: Readonly<Record<string, string>>;
  readonly points: readonly string[];
}

export interface SetupActive {
  readonly revision: string;
  readonly connections: Readonly<Record<string, SetupActiveConnection>>;
}

export interface SetupDraftView {
  readonly view: string;
  readonly draft: SetupDraft;
  readonly active?: SetupActive | null;
}

/** A machine type and what it measures, as typed in the Schema step. */
export interface MachineTypeDraft {
  readonly name: string;
  readonly measures: readonly string[];
}

export type SetupEdit =
  | { readonly edit: 'site_name'; readonly name: string }
  | { readonly edit: 'schema'; readonly pack: string }
  | { readonly edit: 'site_level'; readonly level: string; readonly value: string }
  | { readonly edit: 'schema_upload'; readonly text: string }
  | { readonly edit: 'template'; readonly id: string; readonly schema: string | null }
  | { readonly edit: 'stack'; readonly starters: readonly string[] }
  /** The chosen pack's levels and machine types as edited here; the engine does not take it yet. */
  | { readonly edit: 'schema_shape'; readonly levels: readonly string[]; readonly machine_types: readonly MachineTypeDraft[] }
  | { readonly edit: 'add'; readonly direction: Direction; readonly id: string; readonly adapter: string; readonly version: string }
  | { readonly edit: 'remove'; readonly id: string }
  | { readonly edit: 'settings'; readonly id: string; readonly values: Readonly<Record<string, string>> }
  | { readonly edit: 'secret'; readonly id: string; readonly field: string; readonly value: string | null }
  | { readonly edit: 'certificate'; readonly id: string; readonly field: string; readonly pem: string; /** The file's name as picked (a plain name). */ readonly name?: string }
  | { readonly edit: 'points'; readonly id: string; readonly points: readonly string[] }
  | { readonly edit: 'test'; readonly id: string }
  | { readonly edit: 'browse'; readonly id: string }
  /** Bring a configured connection into the draft, as it runs, to change it. */
  | { readonly edit: 'open'; readonly id: string }
  | { readonly edit: 'sign' }
  /** Map one field of a signed output's contract from a central part, or unmap it (null). */
  | { readonly edit: 'contract_line'; readonly output: string; readonly field: string; readonly part: string | null }
  /** Sign the map as a person left it: every changed line at once, as the contract's next version. */
  | { readonly edit: 'contract_lines'; readonly output: string; readonly lines: readonly LineChange[] }
  /** Sign the contract change Kyubi proposes for an output because the model grew. */
  | { readonly edit: 'contract_proposal'; readonly output: string }
  /** Rename one table of a signed SQL output's contract (reviewed, applied, sealed; rows kept). */
  | { readonly edit: 'contract_language'; readonly output: string; readonly language: string | null }
  | { readonly edit: 'contract_table'; readonly output: string; readonly table: string; readonly name: string }
  /** Map one source field (or `level=name`) into a central part (or `part=name`), or unmap it. */
  | { readonly edit: 'source_contract_line'; readonly source: string; readonly field: string; readonly part: string | null }
  /** Several lines of a source's signed contract at once, one version (a part moved to another field). */
  | { readonly edit: 'source_contract_lines'; readonly source: string; readonly lines: readonly LineChange[] }
  /** Sign the inbound contract Kyubi proposes for a source, exactly as shown (its digest). */
  | { readonly edit: 'source_contract_proposal'; readonly source: string; readonly digest: string; readonly languages?: readonly string[] };

/** The existing front-door status view, only the fields used by these screens. */
export interface OutputView {
  readonly name: string;
  readonly state: string | null;
  readonly diagnostic: string | null;
  readonly backlog_records: number | null;
  readonly puback_at_ms: number | null;
}
export interface RuntimeView {
  readonly at_ms: number;
  readonly phase: 'running' | 'stopped' | 'failed';
  readonly sealed_values: number;
  readonly sealed_gaps: number;
  readonly faces: readonly OutputView[];
}

export interface SiteView { readonly id: string; readonly label: string; readonly purpose: string }
export interface ConnectionView { readonly adapter: string; readonly version: string; readonly protocol: string; readonly address: string | null; readonly tags: number; readonly enabled: boolean; readonly presentation: Presentation | null }
export interface DestinationView { readonly id: string; readonly profile: ConnectionView; readonly state: string | null; readonly cause: string | null; readonly at_ms: number | null; readonly backlog: number | null; readonly down_since_ms: number | null }
export interface SiteOverview { readonly command_help: Readonly<Record<string, string>>; readonly site: SiteView | null; readonly collector: string; readonly runtimes: number; readonly needs_naming: number; readonly named: number; readonly assets: number; readonly missing: number; readonly log_bytes: number | null; readonly capacity_bytes: number | null; readonly storage_at_ms: number | null; readonly intake_paused_since_ms: number | null; readonly reserve_bytes: number | null; readonly set_aside_values: number | null; readonly outputs: readonly DestinationView[]; readonly outputs_not_shown: number }
export interface MeasureView { readonly tag: TagRef; readonly measure: string; readonly kind: string | null; readonly unit: string | null; readonly reading: ReadingView | null }
/** A machine's neighbourhood in the confirmed model and its kind's rules, from the packs. */
export type KindRuleEffect = 'must' | 'usual' | 'can' | 'must_not';
export interface RuleSignal { readonly tag: TagRef; readonly name: string; readonly unit: string | null }
export interface KindRuleView { readonly effect: KindRuleEffect; readonly measures: readonly string[]; readonly sentence: string; readonly kind: string; readonly found: readonly RuleSignal[] }
export interface ModelTableView { readonly entity: string; readonly columns: readonly string[]; readonly references: readonly (readonly [string, string])[] }
/** A relation the packs declare between two machines, with its words both ways. */
export interface LinkKindView { readonly id: string; readonly forward: string; readonly back: string }
/** Another machine at the end of a confirmed relation, with the words read from this one. */
export interface LinkedNode { readonly relation: string; readonly word: string; readonly node: PlantNode }
/** A relation a person proposed (or its removal), waiting for a person. */
export interface LinkProposalView { readonly id: string; readonly from: PlantNode; readonly relation: string; readonly word: string; readonly to: PlantNode; readonly why: string; readonly by: string; readonly at_ms: number; readonly remove: boolean }
export interface LinkProposalsView { readonly items: readonly LinkProposalView[]; readonly total: number; readonly digest: string }
/** A sentence read as a relation: a draft a person checks and proposes. */
export interface LinkDraftView { readonly from: PlantNode; readonly relation: string; readonly word: string; readonly to: PlantNode }
/** A relation between two machines proposed or decided. */
export type RelationshipChange =
  | { readonly operation: 'propose_relationship'; readonly from: string; readonly relation: string; readonly to: string; readonly why: string }
  | { readonly operation: 'remove_relationship'; readonly from: string; readonly relation: string; readonly to: string; readonly why: string }
  | { readonly operation: 'decide_relationship'; readonly proposal: string; readonly approve: boolean; readonly because?: { readonly reason: string; readonly note?: string } };
export interface KindProposalsView { readonly total: number; readonly items: readonly (readonly [string, string])[] }

export interface RelationshipsView {
  readonly broader?: readonly string[];
  readonly evidenced_kinds?: readonly string[];
  readonly machine: PlantNode;
  readonly schema: string;
  readonly is_a: readonly string[];
  readonly part_of: readonly PlantNode[];
  readonly has_part: readonly PlantNode[];
  readonly has_part_not_shown: number;
  readonly links_out: readonly LinkedNode[];
  readonly links_in: readonly LinkedNode[];
  readonly link_kinds: readonly LinkKindView[];
  readonly proposed: readonly LinkProposalView[];
  readonly rules: readonly KindRuleView[];
  readonly tables: readonly ModelTableView[];
  /** Machine kinds in the model: an output on the model layout keeps a view per kind. */
  readonly kinds: readonly string[];
  /** Configured outputs that write the model to SQL, with the names their layout gives. */
  readonly outputs: readonly ModelOutputView[];
}
/** A configured SQL output of the model: its base table, layout, register and per-kind views. */
export interface ModelOutputView { readonly id: string; readonly table: string | null; readonly layout: string; readonly register: string | null; readonly kind_views: readonly (readonly [string, string])[] }
export interface MeasuresView { readonly machine: MachineView | null; readonly view: string; readonly node: PlantNode; readonly parent: PlantNode | null; readonly total: number; readonly page: Page<MeasureView> }

/** How a source flows, from the sealed log (flows read side). */
export interface SourceFlowView { readonly source: string; readonly window_readings: number; readonly window_s: number; readonly reconnects_24h: number; readonly gaps_24h: number; readonly missing_ms_24h: number; readonly connected_since_ms: number | null; readonly last_reading_ms: number | null }
export interface SendTarget { readonly label: string; readonly value: string }
/** What an output sends: each message's shape and where it goes. */
export interface OutputSends { readonly shapes: readonly string[]; readonly targets: readonly SendTarget[]; readonly batch_records: number | null }
export interface OutputFlowView { readonly output: string; readonly records_per_second: number | null; readonly acknowledged: number | null; readonly sends: OutputSends }
export interface FlowsView { readonly at_ms: number; readonly sources: readonly SourceFlowView[]; readonly outputs: readonly OutputFlowView[]; readonly not_tracked: number }

/** Writes on this box: the write gateway's points and its sealed write log; asking, approving
 * and refusing go through `WriteChange`, which the gateway checks and seals. */
/** Who writes a point, as the signed approval policy says. */
export type PointOwnership = 'kyubi' | 'other_writer' | 'handshake';
/** What commissioning a point's fence showed: its controller refused a deliberately stale write
 * (proven), or did not (its writes are then sent as assumed). */
export interface PointFence { readonly proven: boolean; readonly words: string; readonly by: string; readonly at_ms: number }
export interface WritablePoint { readonly alias: string; readonly source: string; readonly address: string; readonly minimum: number; readonly maximum: number; readonly max_step: number; readonly ttl_ms: number; readonly business: boolean; readonly unit: string | null; readonly owner: PointOwnership | null; readonly deadband: number | null; readonly fence: PointFence | null; readonly you_commission: boolean }
/** A point another writer moved while Kyubi owns it: held until an approver releases it. */
export interface HeldPoint { readonly point: string; readonly kyubi: number | null; readonly other: number; readonly unit: string | null; readonly seen_at_ms: number; readonly source: string; readonly held_at_ms: number; readonly hold: string; readonly released_by: readonly string[]; readonly releases_needed: number; readonly you_release: boolean }
export interface WriteField { readonly name: string; readonly value: string }
export interface WaitingWrite { readonly id: string; readonly source: string; readonly address: string; readonly value: number; readonly by: string; readonly at_ms: number; readonly expires_ms: number; readonly reason: string; readonly fields: readonly WriteField[]; readonly signed_by: readonly string[]; readonly unit: string | null }
export type WriteOutcome = 'rejected' | 'sent' | 'refused' | 'not_sent' | 'uncertain' | 'confirmed' | 'manual_check' | 'approved' | 'cancelled' | 'reached' | 'not_reached' | 'created';
export interface WriteReceiptStep { readonly at_ms: number; readonly actor: string | null; readonly value: number | null; readonly evidence: string }
export interface WriteReceipt {
  readonly requested: WriteReceiptStep | null;
  readonly expires_ms: number | null;
  readonly approved: WriteReceiptStep | null;
  readonly attempted: WriteReceiptStep | null;
  readonly before: WriteReceiptStep | null;
  readonly readback: WriteReceiptStep | null;
  readonly evidence: string;
}
export interface LastWrite { readonly id: string; readonly source: string | null; readonly address: string | null; readonly value: number | null; readonly outcome: WriteOutcome; readonly at_ms: number; readonly receipt?: WriteReceipt | null }
export interface WritesView { readonly points: readonly WritablePoint[]; readonly approvers: number; readonly waiting: readonly WaitingWrite[]; readonly last: readonly LastWrite[]; readonly not_kept: number; readonly policy: string | null; readonly you_request: boolean; readonly you_approve: boolean; readonly approvals: ApprovalsView | null; readonly holds: readonly HeldPoint[] }
/** What a person does on the Writes screen; `candidate` is the point (a request) or the request's id. */
export type WriteChange =
  | { readonly change: 'request'; readonly point: string; readonly value: number; readonly reason: string; readonly replace: boolean }
  | { readonly change: 'approve'; readonly id: string }
  | { readonly change: 'refuse'; readonly id: string }
  | { readonly change: 'register_key'; readonly requests: boolean; readonly approves: readonly string[]; readonly recovery?: string }
  | { readonly change: 'sign_policy' }
  | { readonly change: 'discard_policy' }
  | { readonly change: 'clear_kill' }
  | { readonly change: 'acknowledge_recovery' }
  | { readonly change: 'release'; readonly point: string; readonly hold: string }
  | { readonly change: 'commission'; readonly point: string };

/** Signed approvals: the signed approval policy the write gateway sealed, its kill switch and the
 * change waiting for admins' signatures. */
export interface ApprovalKey { readonly credential: string; readonly fingerprint: string }
export interface ApprovalPerson { readonly name: string; readonly keys: readonly ApprovalKey[]; readonly admin: boolean; readonly requests: boolean; readonly approves: readonly string[] }
export interface ApprovalClass { readonly name: string; readonly points: readonly string[]; readonly approvers: number }
export type PolicyChange =
  | { readonly change: 'add_key'; readonly person: string; readonly fingerprint: string }
  | { readonly change: 'remove_key'; readonly person: string; readonly fingerprint: string }
  | { readonly change: 'roles'; readonly person: string; readonly admin: boolean; readonly requests: boolean; readonly approves: readonly string[] }
  | { readonly change: 'remove_person'; readonly person: string }
  | { readonly change: 'class'; readonly name: string; readonly points: readonly string[]; readonly approvers: number; readonly weaker_tier: boolean }
  | { readonly change: 'remove_class'; readonly name: string }
  | { readonly change: 'setting'; readonly name: string; readonly value: string };
export interface ApprovalProposal { readonly version: number; readonly digest: string; readonly changes: readonly PolicyChange[]; readonly signed_by: readonly string[]; readonly needed: number; readonly first: boolean; readonly handed: boolean }
export interface ApprovalsView {
  readonly site: string | null; readonly enrolled: boolean; readonly version: number; readonly digest: string | null;
  readonly people: readonly ApprovalPerson[]; readonly classes: readonly ApprovalClass[];
  readonly stopped: boolean; readonly clears_signed: number; readonly clears_needed: number;
  readonly recovery_open: boolean; readonly recovered_key: string | null; readonly writes_blocked: boolean;
  readonly set_aside: number; readonly last_set_aside: string | null; readonly broken: string | null;
  readonly proposal: ApprovalProposal | null; readonly you_admin: boolean; readonly inbox: boolean;
}
/** What one touch of a security key signs, with the facts the screen words. */
export type WriteAction = 'request' | 'approve' | 'refuse';
/** Bytes exactly as sealed, with what they are: escaped text, or every byte in hex. */
export interface SealedBytes { readonly form: 'text' | 'hex'; readonly shown: string }
export type Signed =
  | { readonly kind: 'write'; readonly action: WriteAction; readonly id: string; readonly point: string; readonly encoding: string; readonly value: number; readonly parameters: SealedBytes | null; readonly unit: string | null; readonly by: string; readonly issued_at_ms: number; readonly expires_at_ms: number; readonly gateway_policy: string; readonly approval_policy: string }
  | { readonly kind: 'key'; readonly person: string }
  | { readonly kind: 'policy'; readonly version: number; readonly changes: readonly PolicyChange[] }
  | { readonly kind: 'clear_kill' }
  | { readonly kind: 'acknowledge_recovery'; readonly fingerprint: string }
  | { readonly kind: 'release'; readonly point: string; readonly kyubi: number | null; readonly other: number; readonly unit: string | null; readonly seen_at_ms: number }
  | { readonly kind: 'commission'; readonly point: string };
export interface Signing { readonly challenge: string; readonly site: string; readonly keys: readonly string[]; readonly register: { readonly name: string; readonly handle: string } | null; readonly what: Signed; readonly digest: string }
/** The security key's answer, each part base64url as the browser gave it. */
export type KeyAnswer =
  | { readonly kind: 'signed'; readonly credential: string; readonly authenticator_data: string; readonly client_data: string; readonly signature: string }
  | { readonly kind: 'registered'; readonly credential: string; readonly attestation: string; readonly client_data: string };

/** Plant documents read into evidence (the document engine); a decision goes through Context. */
/** The dictionary concept a document's own word resolved to: its permanent number, and its wording for display. */
export interface FindingMeaning { readonly id: number; readonly label: string }
export interface DocumentFindingView { readonly kind: string; readonly subject: string; readonly value: string; readonly page: number; readonly place: string; readonly sure: string; readonly how: string; readonly relation: string | null; readonly meaning: FindingMeaning | null }
export interface DocumentDecisionView { readonly confirmed: boolean; readonly by: string; readonly at_ms: number }
export interface DocumentView { readonly name: string; readonly kind: string; readonly version: string; readonly versions: number; readonly pages: number; readonly bytes: number; readonly at_ms: number; readonly links: readonly string[]; readonly proposed: readonly string[]; readonly findings: readonly DocumentFindingView[]; readonly not_shown: number; readonly decision: DocumentDecisionView | null; readonly digest: string }
/** One file for the one upload flow; `from` is where it was uploaded (`machine:P-101`). */
export interface DocumentUpload { readonly name: string; readonly kind: string | null; readonly from: string | null; readonly content: string }
export interface DocumentUploaded { readonly version: string; readonly name: string; readonly kind: string; readonly known: boolean }
export interface DocumentPassageView { readonly name: string; readonly version: string; readonly page: number; readonly text: string; readonly score: number }
export interface RefusedDocument { readonly name: string; readonly reason: string }
/** A kind with how sure and why, strongest evidence first. */
export interface KindScoreView { readonly kind: string; readonly percent: number; readonly reasons: readonly string[] }
/** One machine's proposed kind, or what would decide it. */
export interface KindProposalView { readonly machine: PlantNode; readonly now: string | null; readonly best: KindScoreView | null; readonly runner_up: KindScoreView | null; readonly won_by: string | null; readonly overruled: readonly string[]; readonly would_decide: string | null }
/** Decisions › Kinds: proposals (counted), then machines nothing decides yet. */
/** A site rule Kyubi proposes from confirmed kinds: names starting `contains` are `kind` here. */
export interface KindRuleProposalView { readonly contains: string; readonly kind: string; readonly from: readonly string[] }
export interface MachineKindProposalsView { readonly items: readonly KindProposalView[]; readonly total: number; readonly undecided: number; readonly rules: readonly KindRuleProposalView[]; readonly view: string; readonly digest: string }
/** A finding shown once, with the names of its copies (backup twins). */
export interface FoldedFindingView { readonly finding: DocumentFindingView; readonly copies: readonly string[] }
/** A machine a PLC program describes, and the plant machine of that name with the live tags the file names. */
export interface ProgramMachineView { readonly instance: string; readonly fb_type: string; readonly place: string; readonly line: number; readonly machine: PlantNode | null; readonly tags: readonly string[]; readonly explained: number; readonly tags_total: number }
/** One kept document as a file a person reads (Model › From drawings › a PLC file). */
/** A document drawn as a diagram by the engine's drawing engine: where each item sits and how each tie runs. */
export interface DocumentDrawingView { readonly width: number; readonly height: number; readonly node_width: number; readonly node_height: number; readonly nodes: readonly DrawingNodeView[]; readonly ties: readonly DrawingTieView[]; readonly left_out: number }
export interface DrawingNodeView { readonly item: string; readonly name: string; readonly tag: string | null; readonly x: number; readonly y: number; readonly kind: string | null; readonly symbol: string | null }
export interface DrawingTieView { readonly from: string; readonly to: string; readonly link: string; readonly points: readonly (readonly [number, number])[] }
export interface DrawingMatchView { readonly version: string; readonly resolved: number; readonly total: number; readonly unresolved: readonly (string | null)[] }
export interface DocumentFileView { readonly drawing_matches?: readonly DrawingMatchView[]; readonly more_drawings?: number; readonly document: DocumentView; readonly reader: string; readonly machines: readonly ProgramMachineView[]; readonly machines_not_shown: number; readonly findings: readonly FoldedFindingView[]; readonly total: number; readonly folded: number; readonly matching: number; readonly next: number | null }
export interface DocumentsView { readonly documents: readonly DocumentView[]; readonly not_shown: number; readonly passages: readonly DocumentPassageView[]; readonly refused: readonly RefusedDocument[]; readonly model: string; readonly indexed: number; readonly index_bytes: number }
/** What the learning engine learned (crates/kyubi-learning): packs, ranges, curves, model versions. */
export interface RangeDisplay {
  readonly unit: string | null;
  readonly state_label: string | null;
  readonly outside: readonly { readonly seq: number; readonly at_ms: number; readonly value: number; readonly machine?: string | null; readonly source?: string | null; readonly address?: string | null; readonly agrees?: boolean | null; readonly prior?: readonly number[] | null; readonly fault?: boolean | null }[];
}
export interface LearnedRange { readonly display?: RangeDisplay | null; readonly input: string; readonly state: number; readonly count: number; readonly mean: number; readonly spread: number; readonly low: number; readonly high: number }
/** x, mean y, readings */
export type CurveBin = readonly [number, number, number];
export interface LearnedCurve { readonly units?: readonly string[] | null; readonly a: number; readonly b: number; readonly c: number; readonly r2: number; readonly samples: number; readonly bins: readonly CurveBin[] }
export interface ModelDecisionView { readonly approved: boolean; readonly by: string; readonly at_ms: number }
export interface ModelVersionView { readonly id: string; readonly version: number; readonly parameters: number; readonly held_out_fit: number; readonly held_out_loss: number; readonly held_out: number; readonly from_ms: number; readonly to_ms: number; readonly decision: ModelDecisionView | null }
export interface TrainingRunView { readonly started_ms: number; readonly finished_ms: number; readonly samples: number; readonly epochs: number; readonly first_loss: number; readonly last_loss: number }
export interface LearningPackView { readonly id: string; readonly label: string; readonly description: string; readonly kind: string; readonly inputs: readonly string[]; readonly state: string | null; readonly target: string | null; readonly ranges: readonly LearnedRange[]; readonly outside: number; readonly curve: LearnedCurve | null; readonly samples: number; readonly versions: readonly ModelVersionView[]; readonly last_run: TrainingRunView | null }
export interface LearningView { readonly view: string; readonly packs: readonly LearningPackView[] }
export type LearningChange = { readonly change: 'answer'; readonly seq: number; readonly fault: boolean } | { readonly change: 'train' } | { readonly change: 'approve' } | { readonly change: 'refuse' };

/** The sealed log's own account (log account read side). */
export type ChainCheck = { readonly state: 'empty' } | { readonly state: 'holds'; readonly from: number } | { readonly state: 'broken'; readonly at: number; readonly reason: string };
export interface KeptKind { readonly kind: string; readonly records: number }
export interface KeptView { readonly records: number; readonly kinds: readonly KeptKind[]; readonly head: { readonly id: number; readonly hash: string } | null; readonly check: ChainCheck }

/** How a machine is known, as the engine's code: a source declared it and tags are mapped to
 * it; a source declared it and nothing measures it; tags are mapped to it and no source
 * declared it. The words shown for each are in the strings file. */
export type Presence = 'measured' | 'declared_only' | 'undeclared';
export interface MachineView { readonly node: PlantNode; readonly place: string; readonly schema: string; readonly kind: string | null; readonly requirements: readonly string[]; readonly sources: readonly string[]; readonly last: ReadingView | null; readonly presence: Presence }
export interface MachinesView { readonly view: string; readonly total: number; readonly places: number; readonly page: Page<MachineView> }

// Rules (v27 rules.html), served by the front door from the rules role's rule book;
// `firing`, a card's `now` and `would_have_fired` come from what the rules runtime sealed.

/** firing: its When and Only if hold now; draft: written by Ask, not running, not approved. */
export type RuleState = 'firing' | 'running' | 'paused' | 'waiting' | 'draft';

export interface RuleSummary {
  readonly id: string;
  readonly name: string;
  readonly state: RuleState;
  /** Since when it is in this state; null when the engine does not know. */
  readonly since_ms: number | null;
  /** The rule in one line, as Kyubi reads it. */
  readonly summary: string;
  readonly cross_site: boolean;
  /** A new version of it waits for approval in Decisions. */
  readonly waiting: boolean;
  /** The tags it waits for before it runs (valid names the site does not have yet). */
  readonly waiting_for: readonly string[];
}

export interface RulesView {
  readonly view: string;
  readonly items: readonly RuleSummary[];
}

/** How a When, Only if or Do card stands now. */
export type CardState = 'met' | 'not_met' | 'done' | 'waiting' | 'alarm' | 'idle';

export interface RuleCard {
  readonly text: string;
  /** Which machines and signals, or which output, it uses. */
  readonly detail: string | null;
  /** Its value or outcome now ("3.2 bar · 6 min", "#4182 · 10:50"). */
  readonly now: string | null;
  readonly state: CardState;
}

export interface RuleVersion {
  readonly version: number;
  readonly summary: string;
  readonly asked_by: string | null;
  readonly approved_by: string | null;
  readonly commit: string | null;
  readonly at_ms: number;
  readonly running: boolean;
  /** Made in Git, not by asking: it waits in Decisions. */
  readonly from_git: boolean;
}

export interface RuleDiffLine {
  readonly change: 'same' | 'added' | 'removed' | 'changed';
  readonly text: string;
  readonly detail: string | null;
  /** For a changed line, what it said before. */
  readonly was: string | null;
}

export interface RuleSiteFit {
  readonly site: string;
  readonly box: string;
  readonly this_site: boolean;
  readonly fits: boolean;
  /** What it binds to there, or what is missing. */
  readonly note: string;
  /** Where it stands there: running, offered, can't run yet. */
  readonly state: string;
}

/** One reading in a rule test: a channel as its source names it, a time and a value. */
export interface RuleTestReading {
  readonly device: string;
  readonly adapter: string;
  readonly address: string;
  /** How the source encodes the value: f32be, i64be, bool, ... */
  readonly encoding: string;
  readonly at_ms: number;
  /** Decimal text ("82.5"); a yes/no reading is "1" or "0". */
  readonly value: string;
}

/** A stored test of a rule version; approving the version approves its tests. */
export interface RuleTestCase {
  readonly name: string;
  readonly why: string;
  readonly readings: readonly RuleTestReading[];
  readonly expect: 'fires' | 'quiet';
}

/** How a test did against its version; a version is approved only when every test passed. */
export interface RuleTestResult {
  readonly case: RuleTestCase;
  readonly outcome: 'passed' | 'failed' | 'not_run';
  readonly fired_at_ms: readonly number[];
  /** Why it was not run. */
  readonly note: string | null;
}

/** The readings Kyubi kept between two times, to copy into a test. */
export interface RuleMomentView {
  readonly readings: readonly RuleTestReading[];
  /** More readings were kept than returned. */
  readonly truncated: boolean;
}

export interface RuleView {
  readonly view: string;
  readonly rule: RuleSummary;
  readonly site: string;
  readonly origin: 'ask' | 'git' | 'file';
  readonly version: number;
  readonly approved_by: string | null;
  readonly asked: { readonly sentence: string; readonly by: string; readonly at_ms: number } | null;
  readonly when: readonly RuleCard[];
  readonly only_if: readonly RuleCard[];
  readonly then: readonly RuleCard[];
  /** For a draft: what it would have done over the last days. */
  readonly would_have_fired: { readonly days: number; readonly at_ms: readonly number[] } | null;
  /** The shown version's tests and how each did. */
  readonly tests: readonly RuleTestResult[];
  /** A change asked for and not yet approved: the running version beside the proposed one. */
  readonly proposed: { readonly version: number; readonly asked: string; readonly before: readonly RuleDiffLine[]; readonly after: readonly RuleDiffLine[] } | null;
  readonly versions: readonly RuleVersion[];
  readonly git: { readonly repo: string; readonly branch: string; readonly in_sync: boolean; readonly at_ms: number } | null;
  readonly file: { readonly path: string; readonly text: string } | null;
  readonly sites: readonly RuleSiteFit[];
}

export type RuleChange =
  | { readonly change: 'pause' }
  | { readonly change: 'resume' }
  | { readonly change: 'send'; readonly version: number }
  | { readonly change: 'discard'; readonly version: number }
  | { readonly change: 'restore'; readonly version: number }
  | { readonly change: 'offer'; readonly sites: readonly string[] }
  | { readonly change: 'tests'; readonly version: number; readonly tests: readonly RuleTestCase[] };

// Custom schemas (v27 schemas.html): one model, many ways to name it.
export interface SchemaSummary {
  readonly id: string;
  readonly title: string;
  /** The name template, `{field}` slots over the model. */
  readonly template: string;
  /** Confirmed signals it names; null when it cannot name them all. */
  readonly signals: number | null;
  /** The outputs that send in it. */
  readonly outputs: readonly string[];
  /** Why it cannot name every signal. */
  readonly problem: string | null;
}
export interface SchemasView { readonly view: string; readonly items: readonly SchemaSummary[] }
export interface SchemaName { readonly name: string; readonly signal: SignalRef }
export interface SchemaNamesView { readonly schema: SchemaSummary; readonly text: string; readonly page: Page<SchemaName> }
export interface SignalNamesView { readonly signal: SignalRef; readonly names: readonly { readonly schema: string; readonly name: string | null }[] }
export type SchemaChange = { readonly change: 'put'; readonly text: string } | { readonly change: 'remove' };
export interface SchemaDraftView { readonly sentence: string; readonly state: AskState; readonly text: string | null; readonly provider: string | null; readonly elapsed_ms: number; readonly problem: string | null }

/** Ask the data: a value of an answer (a number, text or nothing). */
export type DataValue = number | string | null;
export interface DataColumnView { readonly name: string; readonly type: string; readonly description: string }
export interface DataTableView { readonly name: string; readonly description: string; readonly columns: readonly DataColumnView[] }
/** The views a query may read and how far one may go. */
export interface DataViewsView { readonly views: readonly DataTableView[]; readonly answer_rows: number; readonly answer_bytes: number; readonly time_ms: number; readonly view_rows: number }
export type DataQueryState = 'running' | 'ready' | 'refused';
export interface DataFilledView { readonly view: string; readonly rows: number; readonly complete: boolean }
/** A query and its answer as it stands. */
export interface DataAnswerView {
  readonly sql: string;
  readonly digest: string;
  readonly state: DataQueryState;
  readonly refused: string | null;
  readonly columns: readonly string[];
  readonly rows: readonly (readonly DataValue[])[];
  readonly truncated: string | null;
  readonly views: readonly DataFilledView[];
  readonly elapsed_ms: number;
}
/** The provider Ask uses; `other` was set up by hand in site.toml and is shown, not changed here. */
export type AskProvider = 'off' | 'claude' | 'local' | 'other';
/** Ask's setup: the provider, whether Ask can be asked and why not, and the upload bounds. */
export interface AskSetupView {
  readonly view: string;
  readonly provider: AskProvider;
  readonly ready: boolean;
  readonly reason: string | null;
  /** A Claude key is kept in the engine's secret store; never the key. */
  readonly key_stored: boolean;
  /** Steps on this computer the engine does not take (starting a local model). */
  readonly owner_steps: readonly string[];
  readonly upload_bytes: number;
  readonly upload_types: readonly string[];
  readonly upload_per_question: number;
}
/** One package that came with Kyubi, as its card shows it. */
export interface BundledPackageView {
  readonly id: string;
  /** Its name as people say it, from its card (empty when the card has none). */
  readonly title: string;
  readonly version: string;
  /** What it connects: plant, business or out. */
  readonly group: 'plant' | 'business' | 'out';
  readonly description: string;
  readonly icon: readonly string[];
  readonly tags: readonly string[];
  /** Suggested for this box's role and not installed yet. */
  readonly suggested: boolean;
  readonly installed: boolean;
}
export type InstallOutcome = 'waiting' | 'installed' | 'already_installed' | 'refused' | 'failed';
/** One chosen package's result, with the reason when it was refused or failed. */
export interface InstallResultView { readonly id: string; readonly result: InstallOutcome; readonly reason: string | null }
/** The packages that came with Kyubi and the last install of some of them. */
export interface PackagesView {
  readonly view: string;
  readonly bundled: readonly BundledPackageView[];
  readonly installing: boolean;
  readonly last: readonly InstallResultView[];
}
/** An upload as kept: by its SHA-256, with who sent it and when. */
export interface UploadView {
  readonly digest: string;
  readonly name: string;
  readonly media_type: string;
  readonly bytes: number;
  readonly by: string;
  readonly at_ms: number;
}

/** An uploaded schema pack as checked: its id when a site can use it, else why not. */
export interface SchemaCheck { readonly id: string | null; readonly problem: string | null }
/** What a person says one position of the tag names is: a level (schema column) or '' to ignore, and what each value means. */
export interface PatternPosition { readonly role: string; readonly typed: boolean; readonly meanings: Readonly<Record<string, string>> }
export interface NamePattern { readonly separator: string; readonly positions: readonly PatternPosition[] }
export type TagShow = 'all' | 'placed' | 'waiting' | 'fit' | 'misfit';
/** What the dictionary reads in a value: its measure and unit, with why. */
export interface MeasureProposal { readonly measure: string; readonly unit: string | null; readonly reason: string }
/** The level Kyubi proposes for a position (empty: ignore it), with why and how sure. */
export interface PositionProposal { readonly role: string; readonly reason: string; readonly confidence: string }
export interface PatternValue { readonly value: string; readonly meaning: string; readonly count: number; readonly unit: string | null; readonly measure: MeasureProposal | null }
export interface PatternColumn { readonly role: string; readonly typed: boolean; readonly distinct: number; readonly values: readonly PatternValue[]; readonly not_shown: number; readonly proposal: PositionProposal | null }
export interface PatternRow { readonly tag: TagRef; readonly name: string; readonly placed: boolean; readonly fits: boolean; readonly confidence?: number | null; readonly place: readonly string[]; readonly why: string; readonly last: string | null; readonly at_ms: number | null }
/** Site › Tags: the naming pattern read from the tag names and the tags with their places. */
export interface TagPatternView {
  readonly group_counts?: Readonly<Record<string, number>> | undefined;
  readonly view: string;
  readonly example: string;
  readonly patterned: number;
  readonly sources: readonly string[];
  readonly levels: readonly ColumnView[];
  /** Levels a tag cannot be placed without that nothing fills yet. */
  readonly missing: readonly ColumnView[];
  readonly pattern: NamePattern;
  readonly positions: readonly PatternColumn[];
  readonly total: number;
  readonly placed: number;
  readonly waiting: number;
  readonly fit: number;
  readonly fit_digest: string;
  readonly misfit: number;
  readonly evidence: readonly EvidenceKind[];
  readonly rows: Page<PatternRow>;
  readonly listed: number;
}
export interface TagPatternRequest { readonly pattern: NamePattern | null; readonly show: TagShow; readonly search: string | null; readonly after: string | null; readonly limit: number }

/** Where a text is typed; the syntax settings name each place's grammar. */
export type SyntaxContext = 'ask' | 'rule' | 'setup';
export type SyntaxSeverity = 'error' | 'warning' | 'info';
export interface SyntaxToken { readonly start: number; readonly end: number; readonly segment: string; readonly text: string; readonly meaning: string | null }
export interface SyntaxDiagnostic { readonly severity: SyntaxSeverity; readonly start: number; readonly end: number; readonly message: string; readonly did_you_mean: readonly string[]; readonly fix: string | null }
export interface SyntaxSuggestion { readonly offer: string; readonly insert: string; readonly label: string }
export interface SyntaxView { readonly grammar: string; readonly tokens: readonly SyntaxToken[]; readonly diagnostics: readonly SyntaxDiagnostic[]; readonly suggestions: readonly SyntaxSuggestion[]; readonly not_shown: number }

/** Each output's mapping contract (docs/designs/output-mapping.md). */
export interface ContractLine { readonly part: string; readonly field: string; readonly by: string }
/** One table's name in a SQL output's contract; `why` says why it carries a suffix. */
export interface ContractTable { readonly role: string; readonly name: string; readonly by: string; readonly why: string | null }
export interface ContractView { readonly languages?: readonly string[]; readonly language?: string; readonly cite: string; readonly base: string; readonly digest: string; readonly losses: readonly string[]; readonly lines: readonly ContractLine[]; /** Its tables' names (SQL outputs; the decoder always fills it). */ readonly tables?: readonly ContractTable[] }
export type FitView =
  | { readonly state: 'takes_everything' }
  | { readonly state: 'loses'; readonly parts: readonly string[] }
  | { readonly state: 'cant_take'; readonly why: string }
  | { readonly state: 'unknown' };
export interface MapPart { readonly name: string; readonly group: string; readonly kind: string }
/** An output field: its object (a table, a card, a body) and why Kyubi's proposal for it is a guess. */
export interface MapField { readonly name: string; readonly kind: string; readonly required: boolean; readonly object: string | null; readonly guess: string | null }
/** One of the target's own objects: what it calls it, what one is made for, or why the map does not fill it. */
export interface MapObject { readonly name: string; readonly title: string; readonly each: string | null; readonly note: string | null }
/** A line of a map not signed yet, and a line a person changed (null part: send nothing in it). */
export interface PreviewLine { readonly part: string; readonly field: string }
export interface LineChange { readonly field: string; readonly part: string | null }
/** A piece of what would be sent, with the output field that produced it and its value alone. */
export interface PreviewPiece { readonly text: string; readonly field: string | null; readonly value: string | null }
export interface PreviewItem { readonly place: string; readonly pieces: readonly PreviewPiece[] }
/** Will send: what the output's own delivering code renders for the newest readings, nothing sent. */
export interface OutputPreviewView { readonly output: string; readonly fit: FitView; readonly items: readonly PreviewItem[]; readonly more: number; readonly at_ms: number | null; readonly unavailable: string | null }
/** A mapped field Kyubi's own writer makes (the target cannot describe itself) or the first write creates. */
export interface UncheckedField { readonly field: string; readonly why: 'self_made' | 'created' }
export interface OutputContractView {
  readonly output: string;
  readonly contract: ContractView | null;
  readonly fit: FitView;
  readonly proposal: ContractView | null;
  readonly paused: string | null;
  /** When the engine began holding it; null when it does not, or has not seen it. */
  readonly paused_since_ms: number | null;
  /** Mapped fields the last check could not check against the target itself (never "takes everything"). */
  readonly unchecked: readonly UncheckedField[];
  readonly parts: readonly MapPart[];
  readonly fields: readonly MapField[];
  readonly objects: readonly MapObject[];
  /** The edge schema's name as people say it. */
  readonly schema: string | null;
  /** A topic or path template whose {part}s it always carries. */
  readonly template: string | null;
}
export interface LanguagePackSummary {
  readonly language: string;
  readonly outputs: readonly string[];
  readonly coverage: readonly {
    readonly group: LanguageReviewRow['group'];
    readonly total: number;
    readonly accepted: number;
    readonly proposed: number;
  }[];
}
export interface LanguagePacksView { readonly packs: readonly LanguagePackSummary[] }

export interface LanguageTermsQuery {
  readonly language: string;
  readonly state: 'to_review' | 'accepted' | 'all';
  readonly group: NonNullable<LanguageTermView['wording']>['group'] | null;
  readonly search: string | null;
  readonly after: number | null;
  readonly limit: number;
}

export interface LanguageReviewRow {
  readonly id: number;
  readonly group: NonNullable<LanguageTermView['wording']>['group'];
  readonly base_label: string;
  readonly candidates: readonly NonNullable<LanguageTermView['wording']>[];
  readonly candidate_digests: readonly string[];
  readonly confidence: 'sure' | 'likely' | 'unknown';
  readonly accepted: LanguageTermView['wording'];
  readonly acceptance: { readonly by: string; readonly at_ms: number } | null;
}

export interface LanguageTermsPage {
  readonly revision: string;
  readonly items: readonly LanguageReviewRow[];
  readonly next: number | null;
}

export interface ReviewedLanguageCandidate {
  readonly id: number;
  readonly digest: string;
}

export type LanguageDecision =
  | { readonly operation: 'language_accept' | 'language_refuse'; readonly language: string; readonly row: ReviewedLanguageCandidate }
  | { readonly operation: 'language_accept_group'; readonly language: string; readonly rows: readonly ReviewedLanguageCandidate[] }
  | { readonly operation: 'language_set_wording'; readonly back?: string; readonly language: string; readonly id: number; readonly label: string; readonly synonyms: readonly string[] };

/** One meaning as a person reads it (docs/designs/thesaurus.md). */
export interface WordView {
  readonly id: number;
  readonly group: 'equipment_class' | 'signal_property' | 'unit' | 'link_kind';
  /** The frozen key other views carry; never shown. */
  readonly key: string;
  readonly label: string;
}

/** Every meaning, labelled in the site's language. */
export interface WordsView {
  readonly language: string | null;
  /** Version of the whole set: it changes when any label does. */
  readonly version: string;
  readonly words: readonly WordView[];
  /** Number to ask after for the next page; null on the last. */
  readonly next: number | null;
}

export interface LanguageTermView {
  readonly language: string;
  readonly id: number;
  readonly wording: {
    readonly group: 'equipment_class' | 'signal_property' | 'unit' | 'link_kind';
    readonly back?: string;
    readonly label: string;
    readonly synonyms: readonly string[];
    readonly base: boolean;
    readonly provenance: readonly { readonly source: string; readonly source_id: string; readonly version: string | null; readonly licence: string }[];
  } | null;
}

export interface OutputContractsView { readonly outputs: readonly OutputContractView[] }
/** Each source's inbound contract: its names mapped into the central schema, read the other way. */
export type SourceVerdict =
  | { readonly state: 'not_signed' }
  | { readonly state: 'places_everything' }
  | { readonly state: 'some_wait'; readonly waiting: number };
export interface SourceMapRow { readonly group: string; readonly part: string; readonly field: string | null; readonly example: string | null; readonly names: number; readonly decided: boolean }
export interface BrokenTag { readonly name: string; readonly why: string }
export interface SourceContractView {
  readonly language_sample?: { readonly parts: number; readonly languages: readonly { readonly language: string; readonly matched: number }[] };
  readonly source: string;
  readonly verdict: SourceVerdict;
  readonly rows: readonly SourceMapRow[];
  readonly contract: ContractView | null;
  readonly proposal: ContractView | null;
  readonly fields: readonly MapField[];
  readonly parts: readonly MapPart[];
  readonly placed: number;
  readonly kept: number;
  readonly broken: readonly BrokenTag[];
  readonly broken_total: number;
}
export interface SourceContractsView { readonly sources: readonly SourceContractView[] }
/** A piece of a received name: the source field the contract reads it as, or null between. */
export interface CameInPiece { readonly text: string; readonly field: string | null }
export interface CameInRow { readonly name: readonly CameInPiece[]; readonly value: string | null; readonly unit: string | null; readonly quality: string | null; readonly at_ms: number | null }
/** What came in from one source: its newest records as received, before mapping; bounded. */
export interface SourceCameInView { readonly source: string; readonly items: readonly CameInRow[]; readonly total: number; readonly unavailable: string | null }
/** What actually landed at one output's target, newest first; bounded and paged, read-only. */
export interface ArrivedRow { readonly place: string; readonly text: string }
export interface OutputArrivedView { readonly output: string; readonly items: readonly ArrivedRow[]; readonly next: string | null; readonly unavailable: string | null }

/** PROTOTYPE (main-work/setup-prototype): what set-up's Plant knowledge step reads. Answered by
 * the browser checks' fake only; no engine has this operation yet. */
export type KnowledgePhase = 'empty' | 'reading' | 'confirmed' | 'words';
/** One kind of file Kyubi reads, and the formats it takes. */
export interface KnowledgeReader { readonly kind: string; readonly formats: string }
/** Why a file was not read, and what a person does about it. */
export interface KnowledgeRefusal { readonly reason: string; readonly fix: string }
/** One file given at set-up: read (what it found), being read (how far) or not read (why). */
export interface KnowledgeFile { readonly name: string; readonly bytes: number; readonly pages: number | null; readonly kind: string; readonly found: string | null; readonly percent: number | null; readonly refused: KnowledgeRefusal | null }
/** A machine the files name: its kind, where it was found; a not-sure one says why. */
export interface KnowledgeMachine { readonly area: string; readonly name: string; readonly kind: string; readonly sure: boolean; readonly from: string; readonly note: string | null; readonly why: string | null }
/** An area of the plant: its machines found (and how many not listed) and tags attached. */
export interface KnowledgeArea { readonly name: string; readonly machines: number; readonly not_listed: number; readonly tags: number }
/** A model part proposed from a person's words, with the words it came from. */
export interface KnowledgeProposal { readonly id: string; readonly part: string; readonly line: string; readonly evidence: string; readonly note: string | null; readonly sure: boolean }
export interface KnowledgeConfirmed { readonly by: string; readonly at_ms: number; readonly machines: number }
/** How Kyubi proposes model parts once sources connect, each with its evidence. */
export interface KnowledgeLater { readonly label: string; readonly text: string }
export interface PlantKnowledgeView {
  readonly phase: KnowledgePhase;
  readonly readers: readonly KnowledgeReader[];
  readonly files: readonly KnowledgeFile[];
  readonly areas: readonly KnowledgeArea[];
  readonly machines: readonly KnowledgeMachine[];
  readonly connections: number;
  readonly confirmed: KnowledgeConfirmed | null;
  readonly said: string | null;
  readonly proposals: readonly KnowledgeProposal[];
  readonly later: readonly KnowledgeLater[];
  readonly digest: string;
}
export type KnowledgeChange =
  | { readonly change: 'no_documents' }
  | { readonly change: 'confirm_machines'; readonly machines: readonly string[] }
  | { readonly change: 'describe'; readonly sentence: string }
  | { readonly change: 'confirm_proposals'; readonly proposals: readonly string[] };

/** PROTOTYPE (main-work/setup-prototype): connecting a business system from Sources or Outputs:
 * kind of system, how it speaks, its profile, its fields, then the map both ways. Answered by
 * the browser checks' fake only. */
export interface ConnectChoice { readonly id: string; readonly label: string; readonly line: string }
/** What a first contact found, and what the account may do there. */
export interface ConnectReached { readonly at_ms: number; readonly answered_ms: number; readonly found: string; readonly can: string; readonly warning: string | null }
export type LinkDirection = 'in' | 'out' | 'both';
export type LinkState = 'confirmed' | 'open' | 'unresolved';
/** One link between a part of Kyubi's model and an item in the system, with its evidence. */
export interface ConnectLink {
  readonly id: string;
  readonly group: string;
  readonly kyubi: string | null;
  readonly kyubi_kind: string;
  readonly direction: LinkDirection;
  readonly system: string | null;
  readonly system_id: string | null;
  readonly percent: number | null;
  readonly evidence: string;
  readonly state: LinkState;
  readonly by: string | null;
}
/** A table Kyubi would create: one row per column, with what it holds. */
export interface ConnectColumn { readonly table: string; readonly column: string; readonly type: string; readonly holds: string }
/** One of Kyubi's fields put into a person's existing column, with the type check. */
export interface ConnectFit {
  readonly id: string;
  readonly table: string;
  readonly table_found: boolean;
  readonly field: string;
  readonly field_type: string;
  readonly column: string | null;
  readonly column_type: string | null;
  readonly fits: boolean;
  readonly why: string | null;
  readonly example: string | null;
  readonly percent: number | null;
  readonly state: LinkState;
}
export interface ConnectTables { readonly schema: string; readonly format: string; readonly create: readonly ConnectColumn[]; readonly existing: readonly ConnectFit[] }
/** One field of the dry run: what Kyubi would send or keep, and where it comes from. */
export interface ConnectTryRow { readonly name: string; readonly field: string; readonly value: string | null; readonly from: string; readonly open: boolean }
export interface ConnectTry { readonly title: string; readonly line: string; readonly rows: readonly ConnectTryRow[]; readonly steps: readonly string[] }
export interface ConnectSystemView {
  readonly categories: readonly ConnectChoice[];
  readonly transports: readonly ConnectChoice[];
  readonly profiles: readonly ConnectChoice[];
  /** The chosen transport's fields, declared by its package like any other setting. */
  readonly fields: readonly SetupField[];
  /** Holds data in tables: the person picks their own tables or lets Kyubi create them. */
  readonly stores: boolean;
  readonly reached: ConnectReached | null;
  readonly links: readonly ConnectLink[];
  readonly tables: ConnectTables | null;
  readonly dry_run: ConnectTry | null;
  readonly digest: string;
}
export type ConnectChange =
  | { readonly change: 'connect'; readonly values: Readonly<Record<string, string>> }
  | { readonly change: 'link'; readonly id: string; readonly accept: boolean }
  | { readonly change: 'add_to_draft'; readonly name: string };
