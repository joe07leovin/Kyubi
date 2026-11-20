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
  | 'audit_unavailable';

export interface ScreenSettings {
  readonly refresh_ms: number;
  readonly page_items: number;
  readonly stale_after_ms: number;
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
  readonly point: string;
  readonly meaning: string | null;
  readonly value: string | null;
  readonly unit: string | null;
  readonly quality: string | null;
  readonly at_ms: number | null;
  readonly gap: GapView | null;
  /** The tag's name is not confirmed now; its readings are kept all the same. */
  readonly unconfirmed: boolean;
}

export interface ReadingsView {
  readonly total: number;
  readonly not_tracked: number;
  readonly page: Page<ReadingView>;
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
}

export interface JobHandle {
  readonly id: string;
}

export type Progress =
  | { readonly state: 'queued' }
  | { readonly state: 'running'; readonly completed: number; readonly total: number | null }
  | { readonly state: 'complete' }
  | { readonly state: 'failed'; readonly error: ErrorCode };

export type MappingEdit =
  | { readonly edit: 'confirm'; readonly tag: TagRef; readonly evidence?: string; readonly asked_at_ms?: number }
  | { readonly edit: 'correct'; readonly tag: TagRef; readonly cells: Readonly<Record<string, string>>; readonly evidence?: string }
  | { readonly edit: 'confirm_look_alikes'; readonly tag: TagRef; readonly evidence?: string }
  | { readonly edit: 'confirm_sure'; readonly machine: string; readonly evidence?: string }
  | { readonly edit: 'reject'; readonly tag: TagRef; readonly reason: string }
  | { readonly edit: 'maintenance'; readonly machine: string };

export interface PageRequest {
  readonly after: string | null;
  readonly limit: number;
}

export type LookQuery =
  | { readonly operation: 'status' }
  | { readonly operation: 'screens' }
  | { readonly operation: 'sources' }
  | ({ readonly operation: 'machines' } & PageRequest)
  | ({ readonly operation: 'measures'; readonly parent: string } & PageRequest)
  | ({ readonly operation: 'readings'; readonly source: string | null } & PageRequest)
  | ({ readonly operation: 'plant'; readonly parent: string | null } & PageRequest)
  | ({ readonly operation: 'unsure' } & PageRequest)
  | ({ readonly operation: 'unknown_words' } & PageRequest);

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
export interface ConnectionView { readonly adapter: string; readonly version: string; readonly protocol: string; readonly address: string | null; readonly tags: number; readonly enabled: boolean }
export interface DestinationView { readonly id: string; readonly profile: ConnectionView; readonly state: string | null; readonly cause: string | null; readonly at_ms: number | null; readonly backlog: number | null }
export interface SiteOverview { readonly command_help: Readonly<Record<string, string>>; readonly site: SiteView | null; readonly collector: string; readonly runtimes: number; readonly needs_naming: number; readonly named: number; readonly assets: number; readonly missing: number; readonly log_bytes: number | null; readonly capacity_bytes: number | null; readonly storage_at_ms: number | null; readonly outputs: readonly DestinationView[]; readonly outputs_not_shown: number }
export interface MeasureView { readonly tag: TagRef; readonly measure: string; readonly kind: string | null; readonly unit: string | null; readonly reading: ReadingView | null }
export interface MeasuresView { readonly machine: MachineView | null; readonly view: string; readonly node: PlantNode; readonly parent: PlantNode | null; readonly total: number; readonly page: Page<MeasureView> }

export interface MachineView { readonly node: PlantNode; readonly place: string; readonly schema: string; readonly kind: string | null; readonly requirements: readonly string[] }
export interface MachinesView { readonly view: string; readonly total: number; readonly places: number; readonly page: Page<MachineView> }
