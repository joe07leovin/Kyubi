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
  readonly source: string;
  readonly state: SourceState;
  readonly cause: string | null;
  readonly down_since_ms: number | null;
  readonly last_received_ms: number | null;
  readonly next_try_ms: number | null;
  readonly received: number;
}

export interface SourcesView {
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
  readonly point: string;
  readonly meaning: string | null;
  readonly value: string | null;
  readonly unit: string | null;
  readonly quality: string | null;
  readonly at_ms: number | null;
  readonly gap: GapView | null;
}

export interface ReadingsView {
  readonly total: number;
  readonly not_tracked: number;
  readonly page: Page<ReadingView>;
}

export interface PlantNode {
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
}

export interface UnsureView {
  readonly view: string;
  readonly columns: readonly ColumnView[];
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
  | { readonly edit: 'confirm'; readonly tag: TagRef }
  | { readonly edit: 'correct'; readonly tag: TagRef; readonly cells: Readonly<Record<string, string>> }
  | { readonly edit: 'confirm_look_alikes'; readonly tag: TagRef };

export interface PageRequest {
  readonly after: string | null;
  readonly limit: number;
}

export type LookQuery =
  | { readonly operation: 'status' }
  | { readonly operation: 'screens' }
  | { readonly operation: 'sources' }
  | ({ readonly operation: 'readings' } & PageRequest)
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
