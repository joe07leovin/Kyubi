// The one checked boundary: every byte from the engine is parsed here into the types in
// types.ts or refused. Type assertions are allowed in this file only, and only after a check.
import type { FindingMeaning, WordView, WordsView, LanguagePackSummary, LanguagePacksView, LanguageTermView, LanguageTermsPage, LanguageReviewRow, SiteLevelChoice, DraftCertificate, ContractLine, ContractTable, ContractView, FitView, MapField, MapObject, MapPart, ArrivedRow, OutputArrivedView, OutputContractView, OutputContractsView, UncheckedField, OutputPreviewView, PreviewItem, PreviewPiece, BrokenTag, SourceContractView, SourceContractsView, SourceMapRow, SourceVerdict, SourceCameInView, CameInRow, CameInPiece,
  NamePattern, PatternPosition, PatternValue, PatternColumn, MeasureProposal, PositionProposal, PatternRow, TagPatternView, SyntaxToken, SyntaxDiagnostic, SyntaxSuggestion, SyntaxView,
  GroupBy,
  NameGroup,
  NameGroupsView,
  NamePreview,
  UnknownName,
  AskProvider,
  AskSetupView,
  BundledPackageView,
  InstallOutcome,
  InstallResultView,
  PackagesView,
  UploadView,
  SchemaDraftView,
  SchemaName,
  SchemaNamesView,
  SchemaSummary,
  SchemasView,
  SignalNamesView,
  OutputView,
  RuntimeView,
  MachineView, MachinesView, SiteView, ConnectionView, DestinationView, SiteOverview, MeasureView, MeasuresView,
  CellView,
  ColumnView,
  ErrorCode,
  EvidenceKind,
  GapView,
  JobHandle,
  AskDraftView,
  AskState,
  Page,
  PlantNode,
  Presence,
  PlantView,
  Progress,
  ReadingView,
  SignalRef,
  TrendBucket,
  TrendSeries,
  TrendView,
  ReadingsView,
  ReplayView,
  Review,
  ScreenSettings,
  AdapterChoice,
  TemplateChoice,
  LearningView, LearningPackView, LearnedRange, LearnedCurve, CurveBin, ModelVersionView, ModelDecisionView, TrainingRunView,
  ApprovalsView, ApprovalPerson, ApprovalClass, ApprovalKey, ApprovalProposal, PolicyChange, Signing, Signed, SealedBytes, WriteAction,
  FlowsView, DocumentsView, DrawingMatchView, DocumentFileView, DocumentDrawingView, DrawingNodeView, DrawingTieView, FoldedFindingView, ProgramMachineView, MachineKindProposalsView, KindProposalView, KindScoreView, KindRuleProposalView, DocumentUploaded, DocumentView, DocumentFindingView, DocumentDecisionView, DocumentPassageView, RefusedDocument, WritesView, WritablePoint, PointFence, HeldPoint, PointOwnership, WaitingWrite, WriteField, LastWrite, WriteOutcome, ChainCheck, KeptKind, KeptView, SourceFlowView, OutputFlowView, OutputSends, SendTarget,
  Presentation,
  Direction,
  DraftConnection,
  FieldKind,
  FoundPoint,
  DraftTest,
  SeenReading,
  SetupChoices,
  SchemaCheck,
  SchemaPreview,
  SetupDraftView,
  SetupField,
  SourceState,
  ViewerView,
  SourceView,
  SourcesView,
  TagRef,
  UnknownWord,
  Unmapped,
  UnsureTag,
  UnsureView,
  RuleCard,
  RuleDiffLine,
  RuleSiteFit,
  RuleSignal,
  KindRuleView,
  ModelTableView,
  KindProposalsView,
  PlantKnowledgeView, KnowledgeReader, KnowledgeRefusal, KnowledgeFile, KnowledgeMachine, KnowledgeArea, KnowledgeProposal, KnowledgeConfirmed, KnowledgeLater,
  ConnectSystemView, ConnectChoice, ConnectReached, ConnectLink, ConnectColumn, ConnectFit, ConnectTables, ConnectTryRow, ConnectTry,
  RelationshipsView,
  ModelOutputView,
  LinkKindView,
  LinkedNode,
  LinkProposalView,
  LinkProposalsView,
  LinkDraftView,
  RuleSummary,
  RuleVersion,
  RuleView,
  RuleMomentView,
  RuleTestCase,
  RuleTestReading,
  RuleTestResult,
  RulesView, DataAnswerView, DataColumnView, DataFilledView, DataQueryState, DataTableView, DataValue, DataViewsView } from './types';

export class ShapeError extends Error {
  constructor(readonly path: string) {
    super(`The engine sent an unexpected answer at ${path}`);
    this.name = 'ShapeError';
  }
}

type Decoder<T> = (value: unknown, path: string) => T;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function object<T>(fields: { readonly [K in keyof T]: Decoder<T[K]> }): Decoder<T> {
  return (value, path) => {
    if (!isRecord(value)) {
      throw new ShapeError(path);
    }
    const out: Partial<Record<keyof T, unknown>> = {};
    for (const key of Object.keys(fields) as (keyof T & string)[]) {
      out[key] = fields[key](value[key], `${path}.${key}`);
    }
    return out as T;
  };
}

const text: Decoder<string> = (value, path) => {
  if (typeof value !== 'string') {
    throw new ShapeError(path);
  }
  return value;
};

const count: Decoder<number> = (value, path) => {
  if (typeof value !== 'number' || !Number.isFinite(value)) {
    throw new ShapeError(path);
  }
  return value;
};

const flag: Decoder<boolean> = (value, path) => {
  if (typeof value !== 'boolean') {
    throw new ShapeError(path);
  }
  return value;
};

/** A field an older engine leaves out: `fallback` when absent, else `inner`. */
function absent<T>(inner: Decoder<T>, fallback: T): Decoder<T> {
  return (value, path) => (value === undefined ? fallback : inner(value, path));
}

function nullable<T>(inner: Decoder<T>): Decoder<T | null> {
  return (value, path) => (value === null || value === undefined ? null : inner(value, path));
}

function list<T>(inner: Decoder<T>): Decoder<readonly T[]> {
  return (value, path) => {
    if (!Array.isArray(value)) {
      throw new ShapeError(path);
    }
    return value.map((item: unknown, index) => inner(item, `${path}[${String(index)}]`));
  };
}

function oneOf<T extends string>(words: readonly T[]): Decoder<T> {
  return (value, path) => {
    const found = words.find((word) => word === value);
    if (found === undefined) {
      throw new ShapeError(path);
    }
    return found;
  };
}

function page<T>(inner: Decoder<T>): Decoder<Page<T>> {
  return object<Page<T>>({ items: list(inner), next: nullable(text) });
}

export const errorCodes: readonly ErrorCode[] = [
  'unauthorized',
  'forbidden',
  'try_later',
  'timeout',
  'budget',
  'invalid_request',
  'unknown_review',
  'conflict',
  'approval_required',
  'expired',
  'not_found',
  'unsupported',
  'unavailable',
  'audit_unavailable',
  'refused',
];

const word = oneOf(errorCodes);
/** A refusal word; a stated reason (`{"refused": code}` in a job's failure) is `refused`. */
export const errorCode: Decoder<ErrorCode> = (value, path) => (isRecord(value) && typeof value.refused === 'string' ? 'refused' : word(value, path));

/** The engine's refusal body: its word, and for a stated reason its code and plain sentence. */
export const refusal: Decoder<{ readonly error: ErrorCode; readonly code: string | null; readonly message: string | null }> = (value, path) => {
  if (!isRecord(value)) {
    throw new ShapeError(path);
  }
  const error = errorCode(value.error, `${path}.error`);
  return {
    error,
    code: error === 'refused' && typeof value.code === 'string' ? value.code : null,
    message: error === 'refused' && typeof value.message === 'string' ? value.message : null,
  };
};

export const screenSettings = object<ScreenSettings>({
  refresh_ms: count,
  page_items: count,
  stale_after_ms: count,
  change_wait_ms: count,
  card_values: count,
  calls_at_once: count,
  notice_ms: count,
  confirm_tags: count,
});

const sourceStates: readonly SourceState[] = ['up', 'stale', 'retrying', 'stopped', 'unknown'];

const siteView = object<SiteView>({ id: text, label: text, purpose: text });
const presentation = object<Presentation>({ icon: list(text), tags: list(text) });
const connectionView = object<ConnectionView>({ adapter: text, version: text, protocol: text, address: nullable(text), tags: count, enabled: flag, presentation: nullable(presentation) });
const destinationView = object<DestinationView>({ id: text, profile: connectionView, state: nullable(text), cause: nullable(text), at_ms: nullable(count), backlog: nullable(count), down_since_ms: nullable(count) });
const helpMap: Decoder<Readonly<Record<string, string>>> = (value, path) => {
  if (!isRecord(value)) { throw new ShapeError(path); }
  return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, text(item, `${path}.${key}`)]));
};
const siteOverview = object<SiteOverview>({ command_help: helpMap, site: nullable(siteView), collector: text, runtimes: count, needs_naming: count, named: count, assets: count, missing: count, log_bytes: nullable(count), capacity_bytes: nullable(count), storage_at_ms: nullable(count), intake_paused_since_ms: nullable(count), reserve_bytes: nullable(count), set_aside_values: nullable(count), outputs: list(destinationView), outputs_not_shown: count });

const sourceView = object<SourceView>({
  profile: nullable(connectionView),
  source: text,
  state: oneOf(sourceStates),
  cause: nullable(text),
  down_since_ms: nullable(count),
  last_received_ms: nullable(count),
  next_try_ms: nullable(count),
  received: count,
});

export const sourcesView = object<SourcesView>({
  overview: siteOverview,
  at_ms: count,
  sampled_ms: nullable(count),
  sources: list(sourceView),
  not_shown: count,
});

const gapView = object<GapView>({ cause: text, last_seen_ms: count });

const readingView = object<ReadingView>({
  source: nullable(text),
  address: nullable(text),
  point: text,
  meaning: nullable(text),
  value: nullable(text),
  unit: nullable(text),
  quality: nullable(text),
  at_ms: nullable(count),
  gap: nullable(gapView),
  unconfirmed: flag,
  // A reading from an engine before name parts: its name is one part.
  parts: (value, path) => (value === undefined ? [] : list(text)(value, path)),
});

const signalRef = object<SignalRef>({ source: text, address: text });

/** start, min, max, average, last, count */
const BUCKET_FIELDS = 6;

const trendBucket: Decoder<TrendBucket> = (value, path) => {
  if (!Array.isArray(value) || value.length !== BUCKET_FIELDS) {
    throw new ShapeError(path);
  }
  const [start, min, max, avg, last, n] = (value as unknown[]).map((item, index) => count(item, `${path}[${String(index)}]`));
  return [start ?? 0, min ?? 0, max ?? 0, avg ?? 0, last ?? 0, n ?? 0];
};

export const trendView = object<TrendView>({
  series: list(object<TrendSeries>({ signal: signalRef, width_ms: count, buckets: list(trendBucket) })),
});

export const readingsView = object<ReadingsView>({
  total: count,
  not_tracked: count,
  page: page(readingView),
  replaying: nullable(object<ReplayView>({ read: count, of: count })),
});

const plantNode = object<PlantNode>({
  measures: count,
  id: text,
  level: nullable(text),
  label: text,
  class: nullable(text),
  children: count,
});

const unmapped = object<Unmapped>({ declined: count, not_sure: count, not_in_mapping: count });

export const plantView = object<PlantView>({ view: text, unmapped, page: page(plantNode) });

const tagRef = object<TagRef>({ device: text, address: text });
const cellView = object<CellView>({ column: text, value: text });
const columnView = object<ColumnView>({ column: text, header: text });

const unsureTag = object<UnsureTag>({
  cohort: tagRef,
  tag: tagRef,
  name: text,
  guess: list(cellView),
  confidence: text,
  reason: text,
  look_alikes: count,
  problems: list(text),
  state: oneOf(['unknown', 'proposed', 'confirmed', 'to_reconfirm', 'rejected']),
  machine: text,
  proposed: text,
  unknown: text,
  ask: text,
  questions: list(text),
  shifted_at_ms: nullable(count),
  unmatched: (value, path) => (value === undefined ? '' : text(value, path)),
  missing: (value, path) => (value === undefined ? [] : list(text)(value, path)),
});

const evidenceKind = object<EvidenceKind>({ id: text, label: text, needs_shift: flag });

export const unsureView = object<UnsureView>({
  view: text,
  columns: list(columnView),
  evidence: list(evidenceKind),
  total: count,
  page: page(unsureTag),
});

const nameGroup = object<NameGroup>({
  key: text,
  by: oneOf<GroupBy>(['sure', 'pattern', 'machine']),
  label: text,
  proposed: text,
  count: count,
  preview: list(object<NamePreview>({ tag: tagRef, name: text, proposed: text })),
  digest: text,
});

const meanings: Decoder<Readonly<Record<string, string>>> = (value, path) => {
  if (!isRecord(value)) { throw new ShapeError(path); }
  const out: Record<string, string> = {};
  for (const [key, meaning] of Object.entries(value)) { out[key] = text(meaning, `${path}.${key}`); }
  return out;
};
const patternPosition = object<PatternPosition>({ role: text, typed: flag, meanings });
export const namePattern = object<NamePattern>({ separator: text, positions: list(patternPosition) });
const measureProposal = object<MeasureProposal>({ measure: text, unit: nullable(text), reason: text });
const positionProposal = object<PositionProposal>({ role: text, reason: text, confidence: text });
const patternValue = object<PatternValue>({ value: text, meaning: text, count, unit: nullable(text), measure: nullable(measureProposal) });
const patternColumn = object<PatternColumn>({ role: text, typed: flag, distinct: count, values: list(patternValue), not_shown: count, proposal: nullable(positionProposal) });
const patternRow = object<PatternRow>({ tag: tagRef, name: text, placed: flag, fits: flag, confidence: (value, path) => value == null ? null : count(value, path), place: list(text), why: text, last: nullable(text), at_ms: nullable(count) });
export const tagPatternView = object<TagPatternView>({
  group_counts: (value, path) => value === undefined ? undefined : record(count)(value, path),
  view: text,
  example: text,
  patterned: count,
  sources: list(text),
  levels: list(columnView),
  missing: (value, path) => (value === undefined ? [] : list(columnView)(value, path)),
  pattern: namePattern,
  positions: list(patternColumn),
  total: count,
  placed: count,
  waiting: count,
  fit: count,
  fit_digest: text,
  misfit: count,
  evidence: list(evidenceKind),
  rows: page(patternRow),
  listed: count,
});
const syntaxToken = object<SyntaxToken>({ start: count, end: count, segment: text, text, meaning: nullable(text) });
const syntaxDiagnostic = object<SyntaxDiagnostic>({ severity: oneOf(['error', 'warning', 'info'] as const), start: count, end: count, message: text, did_you_mean: list(text), fix: nullable(text) });
const syntaxSuggestion = object<SyntaxSuggestion>({ offer: text, insert: text, label: text });
export const syntaxView = object<SyntaxView>({ grammar: text, tokens: list(syntaxToken), diagnostics: list(syntaxDiagnostic), suggestions: list(syntaxSuggestion), not_shown: count });

export const nameGroupsView = object<NameGroupsView>({
  view: text,
  sure_at_percent: count,
  sure: nameGroup,
  likely: list(nameGroup),
  likely_not_shown: count,
  unknown: list(object<UnknownName>({ missing: (value, path) => value === undefined ? [] : list(text)(value, path), tag: tagRef, name: text, machine: text, machine_tags: count, reason: text })),
  unknown_total: count,
});

export const unknownWords = page(object<UnknownWord>({ column: text, word: text }));

const review = object<Review>({ digest: text, expires_at_ms: count, approval_required: flag });

export const reviewResult: Decoder<Review> = (value, path) => {
  if (!isRecord(value) || value.state !== 'ready') {
    throw new ShapeError(path);
  }
  return review(value.value, `${path}.value`);
};

export const writeReviewResult: Decoder<Review & { readonly command_id: string | null; readonly signing: Signing | null }> = (value, path) => {
  const reviewed = reviewResult(value, path);
  const body = isRecord(value) && isRecord(value.value) ? value.value : {};
  return { ...reviewed, command_id: nullable(text)(body.command_id, `${path}.value.command_id`), signing: nullable(signing)(body.signing, `${path}.value.signing`) };
};

export const jobHandle = object<JobHandle>({ id: text });
const askStates: readonly AskState[] = ['drafting', 'ready', 'failed', 'kept'];
export const askDraftView = object<AskDraftView>({
  sentence: text,
  state: oneOf(askStates),
  for_each: nullable(text),
  when: nullable(text),
  only_if: nullable(text),
  then: nullable(text),
  assumptions: list(text),
  id: nullable(text),
  provider: nullable(text),
  elapsed_ms: count,
  problem: nullable(text),
});

export const viewerView = object<ViewerView>({ person: nullable(text), role: nullable(text), roles: list(text) });

function record<T>(inner: Decoder<T>): Decoder<Readonly<Record<string, T>>> {
  return (value, path) => {
    if (!isRecord(value)) {
      throw new ShapeError(path);
    }
    const out: Record<string, T> = {};
    for (const [key, item] of Object.entries(value)) {
      out[key] = inner(item, `${path}.${key}`);
    }
    return out;
  };
}

const fieldKind: Decoder<FieldKind> = (value, path) => {
  if (!isRecord(value)) {
    throw new ShapeError(path);
  }
  switch (value.type) {
    case 'text':
    case 'endpoint':
    case 'boolean':
    case 'reference':
      return { type: value.type };
    case 'unsigned':
    case 'decimal':
      return { type: value.type, min: count(value.min, `${path}.min`), max: count(value.max, `${path}.max`), unit: text(value.unit, `${path}.unit`) };
    case 'choice':
      return { type: 'choice', options: list(object({ value: text, label: text }))(value.options, `${path}.options`) };
    case 'list':
      return { type: 'list', element: oneOf<'string' | 'object'>(['string', 'object'])(value.element, `${path}.element`), unique: flag(value.unique, `${path}.unique`) };
    default:
      throw new ShapeError(`${path}.type`);
  }
};

const setupField = object<SetupField>({ id: text, label: text, help: text, required: flag, max_bytes: count, kind: fieldKind, default: nullable(text), draft: nullable(text), essential: nullable(flag) });

export const flowsView = object<FlowsView>({
  at_ms: count,
  sources: list(object<SourceFlowView>({ source: text, window_readings: count, window_s: count, reconnects_24h: count, gaps_24h: count, missing_ms_24h: count, connected_since_ms: nullable(count), last_reading_ms: nullable(count) })),
  outputs: list(object<OutputFlowView>({ output: text, records_per_second: nullable(count), acknowledged: nullable(count), sends: object<OutputSends>({ shapes: list(text), targets: list(object<SendTarget>({ label: text, value: text })), batch_records: nullable(count) }) })),
  not_tracked: count,
});

const chainCheck: Decoder<ChainCheck> = (value, path) => {
  if (!isRecord(value)) {
    throw new ShapeError(path);
  }
  switch (value.state) {
    case 'empty':
      return { state: 'empty' };
    case 'holds':
      return { state: 'holds', from: count(value.from, `${path}.from`) };
    case 'broken':
      return { state: 'broken', at: count(value.at, `${path}.at`), reason: text(value.reason, `${path}.reason`) };
    default:
      throw new ShapeError(`${path}.state`);
  }
};

export const documentUploaded = object<DocumentUploaded>({ version: text, name: text, kind: text, known: flag });

const documentFindingView = object<DocumentFindingView>({ kind: text, subject: text, value: text, page: count, place: text, sure: text, how: text, relation: nullable(text), meaning: nullable(object<FindingMeaning>({ id: count, label: text })) });
const documentView = object<DocumentView>({
  name: text, kind: text, version: text, versions: count, pages: count, bytes: count, at_ms: count, links: list(text), proposed: list(text),
  findings: list(documentFindingView),
  not_shown: count,
  decision: nullable(object<DocumentDecisionView>({ confirmed: flag, by: text, at_ms: count })),
  digest: text,
});

const drawingMatches = list(object<DrawingMatchView>({ version: text, resolved: count, total: count, unresolved: list(nullable(text)) }));
const kindScoreView = object<KindScoreView>({ kind: text, percent: count, reasons: list(text) });
export const machineKindProposalsView = object<MachineKindProposalsView>({
  items: list(object<KindProposalView>({ machine: plantNode, now: nullable(text), best: nullable(kindScoreView), runner_up: nullable(kindScoreView), won_by: nullable(text), overruled: list(text), would_decide: nullable(text) })),
  total: count,
  undecided: count,
  rules: (value, path) => (value === undefined ? [] : list(object<KindRuleProposalView>({ contains: text, kind: text, from: list(text) }))(value, path)),
  view: text,
  digest: text,
});

const coordinate: Decoder<number> = (value, path) => {
  if (typeof value !== 'number' || !Number.isSafeInteger(value)) { throw new ShapeError(path); }
  return value;
};
const point: Decoder<readonly [number, number]> = (value, path) => {
  const pair = list(coordinate)(value, path);
  const [x, y, ...more] = pair;
  if (x === undefined || y === undefined || more.length > 0) { throw new ShapeError(path); }
  return [x, y];
};
export const documentDrawingView = object<DocumentDrawingView>({
  width: count, height: count, node_width: count, node_height: count, left_out: count,
  nodes: list(object<DrawingNodeView>({ item: text, name: text, tag: nullable(text), x: coordinate, y: coordinate, kind: nullable(text), symbol: nullable(text) })),
  ties: list(object<DrawingTieView>({ from: text, to: text, link: text, points: list(point) })),
});
export const documentFileView = object<DocumentFileView>({
  drawing_matches: (value, path) => value === undefined ? [] : drawingMatches(value, path),
  more_drawings: (value, path) => value === undefined ? 0 : count(value, path),
  document: documentView,
  reader: text,
  machines: list(object<ProgramMachineView>({ instance: text, fb_type: text, place: text, line: count, machine: nullable(plantNode), tags: list(text), explained: count, tags_total: count })),
  machines_not_shown: count,
  findings: list(object<FoldedFindingView>({ finding: documentFindingView, copies: list(text) })),
  total: count,
  folded: count,
  matching: count,
  next: nullable(count),
});

export const documentsView = object<DocumentsView>({
  documents: list(documentView),
  not_shown: count,
  passages: list(object<DocumentPassageView>({ name: text, version: text, page: count, text, score: count })),
  refused: list(object<RefusedDocument>({ name: text, reason: text })),
  model: text,
  indexed: count,
  index_bytes: count,
});

const receiptStep = object<import('./types').WriteReceiptStep>({ at_ms: count, actor: nullable(text), value: nullable(count), evidence: text });
const writeReceipt = object<import('./types').WriteReceipt>({
  requested: nullable(receiptStep), expires_ms: nullable(count), approved: nullable(receiptStep),
  attempted: nullable(receiptStep), before: nullable(receiptStep), readback: nullable(receiptStep), evidence: text,
});

export const writesView = object<WritesView>({
  points: list(object<WritablePoint>({ alias: text, source: text, address: text, minimum: count, maximum: count, max_step: count, ttl_ms: count, business: flag, unit: nullable(text), owner: absent(nullable(oneOf<PointOwnership>(['kyubi', 'other_writer', 'handshake'])), null), deadband: absent(nullable(count), null), fence: absent(nullable(object<PointFence>({ proven: flag, words: text, by: text, at_ms: count })), null), you_commission: absent(flag, false) })),
  approvers: count,
  waiting: list(object<WaitingWrite>({ id: text, source: text, address: text, value: count, by: text, at_ms: count, expires_ms: count, reason: text, fields: list(object<WriteField>({ name: text, value: text })), signed_by: absent(list(text), []), unit: nullable(text) })),
  last: list(object<LastWrite>({ id: text, source: nullable(text), address: nullable(text), value: nullable(count), outcome: oneOf<WriteOutcome>(['rejected', 'sent', 'refused', 'not_sent', 'uncertain', 'confirmed', 'manual_check', 'approved', 'cancelled', 'reached', 'not_reached', 'created']), at_ms: count, receipt: nullable(writeReceipt) })),
  not_kept: count,
  policy: nullable(text),
  you_request: flag,
  you_approve: flag,
  approvals: nullable((value, path) => approvalsView(value, path)),
  holds: absent(list(object<HeldPoint>({ point: text, kyubi: nullable(count), other: count, unit: nullable(text), seen_at_ms: count, source: text, held_at_ms: count, hold: text, released_by: list(text), releases_needed: count, you_release: absent(flag, false) })), []),
});

/** x, mean y, readings */
const CURVE_BIN_FIELDS = 3;
const curveBin: Decoder<CurveBin> = (value, path) => {
  if (!Array.isArray(value) || value.length !== CURVE_BIN_FIELDS) {
    throw new ShapeError(path);
  }
  const [x, y, n] = (value as unknown[]).map((item, index) => count(item, `${path}[${String(index)}]`));
  return [x ?? 0, y ?? 0, n ?? 0];
};

export const learningView = object<LearningView>({
  view: text,
  packs: list(object<LearningPackView>({
    id: text, label: text, description: text, kind: text, inputs: list(text), state: nullable(text), target: nullable(text),
    ranges: list(object<LearnedRange>({ display: nullable(object<NonNullable<LearnedRange['display']>>({
      unit: nullable(text), state_label: nullable(text),
      outside: list(object({ seq: count, at_ms: count, value: count, machine: nullable(text), source: nullable(text), address: nullable(text), prior: nullable(list(count)), fault: nullable(flag), agrees: nullable(flag) })),
    })), input: text, state: count, count, mean: count, spread: count, low: count, high: count })),
    outside: count,
    curve: nullable(object<LearnedCurve>({ units: nullable(list(text)), a: count, b: count, c: count, r2: count, samples: count, bins: list(curveBin) })),
    samples: count,
    versions: list(object<ModelVersionView>({ id: text, version: count, parameters: count, held_out_fit: count, held_out_loss: count, held_out: count, from_ms: count, to_ms: count, decision: nullable(object<ModelDecisionView>({ approved: flag, by: text, at_ms: count })) })),
    last_run: nullable(object<TrainingRunView>({ started_ms: count, finished_ms: count, samples: count, epochs: count, first_loss: count, last_loss: count })),
  })),
});

export const keptView = object<KeptView>({
  records: count,
  kinds: list(object<KeptKind>({ kind: text, records: count })),
  head: nullable(object({ id: count, hash: text })),
  check: chainCheck,
});

export const schemaCheck = object<SchemaCheck>({ id: nullable(text), problem: nullable(text) });

export const schemaPreview = object<SchemaPreview>({
  pack: text,
  tree: object({ levels: list(text), machine_types: list(text) }),
  sample: object({ topic: text, payload: text, lead: (value, path) => (value === undefined ? [] : list(text)(value, path)) }),
});

const adapterChoices = list(object<AdapterChoice>({ direction: oneOf<Direction>(['in', 'out']), id: text, version: text, setup: object({ label: text, description: text, fields: list(setupField) }), presentation: nullable(presentation) }));

export const setupChoices = object<SetupChoices>({
  schemas: list(object({ id: text, title: text, line: text, icon: list(text), recommended: flag, machine_types: list(text), measures: (value, path) => (value === undefined ? {} : record(list(text))(value, path)), levels: list(text), site_levels: (value, path) => (value === undefined ? [] : list(object<SiteLevelChoice>({ field: text, label: text, required: flag }))(value, path)), example: text, category: text, in_use: flag })),
  adapters: (value, path) => {
    const seen = new Set<string>();
    return adapterChoices(value, path).filter((adapter) => {
      // Historical package pins share the same user-selectable release.
      const key = JSON.stringify([adapter.direction, adapter.id, adapter.version]);
      if (seen.has(key)) { return false; }
      seen.add(key);
      return true;
    });
  },
  collector: nullable(text),
  templates: list(object<TemplateChoice>({
    id: text, label: text, description: text, card: nullable(presentation), schema: nullable(text),
    machine_kinds: list(object({ name: text, measures: list(text) })),
    sources: list(text), outputs: list(text),
    rules: list(object({ name: text, sentence: text })),
    stack: list(text), samples: list(text),
  })),
});

const draftChange = object({ by: text, at_ms: count });
const draftConnection = object<DraftConnection>({
  id: text, adapter: text, version: text,
  values: record(text), secrets: record(draftChange), points: list(text),
  found: list(object<FoundPoint>({
    channel: object({ address: text, encoding: text }),
    name: nullable(text),
    group: nullable(text),
    // Left out by the engine when empty.
    path: (value, path) => (value === undefined ? [] : list(text)(value, path)),
    details: (value, path) => (value === undefined ? {} : record(text)(value, path)),
  })),
  test: nullable(object<DraftTest>({
    at_ms: count, ok: flag, cause: nullable(text), field: nullable(text),
    // Left out by the engine when the test saw nothing.
    preview: (value, path) => (value === undefined ? [] : list(object<SeenReading>({ address: text, value: text, at_ms: count }))(value, path)),
  })),
  // Left out by the engine for a new connection.
  replaces: (value, path) => (value === undefined ? false : flag(value, path)),
  // Left out by the engine when no file was uploaded.
  certificates: (value, path) => (value === undefined ? {} : record(object<DraftCertificate>({ subject: text, not_after_ms: nullable(count), by: text, at_ms: count, name: nullable(text) }))(value, path)),
});

export const setupDraftView = object<SetupDraftView>({
  view: text,
  draft: object({ site_name: nullable(text), schema: nullable(text), site_levels: (value, path) => (value === undefined ? {} : record(text)(value, path)), template: nullable(text), stack: list(text), sources: list(draftConnection), outputs: list(draftConnection), parts: record(draftChange), signed: nullable(object({ by: text, at_ms: count, ok: flag, cause: nullable(text) })), changed: nullable(draftChange) }),
  active: nullable(object({ revision: text, connections: record(object({ values: record(text), points: list(text) })) })),
});

export const progress: Decoder<Progress> = (value, path) => {
  if (!isRecord(value)) {
    throw new ShapeError(path);
  }
  switch (value.state) {
    case 'queued':
      return { state: 'queued' };
    case 'complete':
      return { state: 'complete' };
    case 'running':
      return {
        state: 'running',
        completed: count(value.completed, `${path}.completed`),
        total: nullable(count)(value.total, `${path}.total`),
      };
    case 'failed':
      return { state: 'failed', error: errorCode(value.error, `${path}.error`), ...(isRecord(value.error) && typeof value.error.refused === 'string' ? { reason: value.error.refused } : {}) };
    default:
      throw new ShapeError(`${path}.state`);
  }
};

export function decode<T>(decoder: Decoder<T>, value: unknown): T {
  return decoder(value, 'answer');
}

const outputView = object<OutputView>({
  name: text, state: nullable(text), diagnostic: nullable(text),
  backlog_records: nullable(count), puback_at_ms: nullable(count),
});
export const runtimeView = object<RuntimeView>({
  at_ms: count, phase: oneOf(['running', 'stopped', 'failed']),
  sealed_values: count, sealed_gaps: count, faces: list(outputView),
});

const measureView = object<MeasureView>({ tag: tagRef, measure: text, kind: nullable(text), unit: nullable(text), reading: nullable(readingView) });
const machineView = object<MachineView>({ node: plantNode, place: text, schema: text, kind: nullable(text), requirements: list(text), sources: list(text), last: nullable(readingView), presence: oneOf<Presence>(['measured', 'declared_only', 'undeclared']) });
export const machinesView = object<MachinesView>({ view: text, total: count, places: count, page: page(machineView) });
const PAIR = 2;
const pairOfText: Decoder<readonly [string, string]> = (value, path) => {
  if (!Array.isArray(value) || value.length !== PAIR || typeof value[0] !== 'string' || typeof value[1] !== 'string') { throw new ShapeError(path); }
  return [value[0], value[1]];
};
const ruleSignal = object<RuleSignal>({ tag: tagRef, name: text, unit: nullable(text) });
const kindRuleView = object<KindRuleView>({ effect: oneOf(['must', 'usual', 'can', 'must_not'] as const), measures: list(text), sentence: text, kind: text, found: list(ruleSignal) });
const modelTableView = object<ModelTableView>({ entity: text, columns: list(text), references: list(pairOfText) });
const linkKindView = object<LinkKindView>({ id: text, forward: text, back: text });
const linkedNode = object<LinkedNode>({ relation: text, word: text, node: plantNode });
const linkProposalView = object<LinkProposalView>({ id: text, from: plantNode, relation: text, word: text, to: plantNode, why: text, by: text, at_ms: count, remove: flag });
export const linkProposalsView = object<LinkProposalsView>({ items: list(linkProposalView), total: count, digest: text });
export const linkDraftView = object<LinkDraftView>({ from: plantNode, relation: text, word: text, to: plantNode });
const modelOutputView = object<ModelOutputView>({ id: text, table: nullable(text), layout: text, register: nullable(text), kind_views: list(pairOfText) });
export const kindProposalsView = object<KindProposalsView>({ total: count, items: list(pairOfText) });
const optionalTerms: Decoder<readonly string[]> = (value, path) => value === undefined ? [] : list(text)(value, path);
export const relationshipsView = object<RelationshipsView>({
  machine: plantNode, schema: text, is_a: list(text), part_of: list(plantNode), has_part: list(plantNode), has_part_not_shown: count,
  links_out: list(linkedNode), links_in: list(linkedNode), link_kinds: list(linkKindView), proposed: list(linkProposalView),
  rules: list(kindRuleView), tables: list(modelTableView),
  broader: optionalTerms, evidenced_kinds: optionalTerms, kinds: list(text), outputs: list(modelOutputView),
});
export const measuresView = object<MeasuresView>({ machine: nullable(machineView), view: text, node: plantNode, parent: nullable(plantNode), total: count, page: page(measureView) });

// Rules: the shapes the v27 Rules screen needs (not served by the front door yet).
const ruleSummary = object<RuleSummary>({ id: text, name: text, state: oneOf(['firing', 'running', 'paused', 'waiting', 'draft'] as const), since_ms: nullable(count), summary: text, cross_site: flag, waiting: flag, waiting_for: list(text) });
export const rulesView = object<RulesView>({ view: text, items: list(ruleSummary) });
const ruleCard = object<RuleCard>({ text, detail: nullable(text), now: nullable(text), state: oneOf(['met', 'not_met', 'done', 'waiting', 'alarm', 'idle'] as const) });
const ruleVersion = object<RuleVersion>({ version: count, summary: text, asked_by: nullable(text), approved_by: nullable(text), commit: nullable(text), at_ms: count, running: flag, from_git: flag });
const diffLine = object<RuleDiffLine>({ change: oneOf(['same', 'added', 'removed', 'changed'] as const), text, detail: nullable(text), was: nullable(text) });
const siteFit = object<RuleSiteFit>({ site: text, box: text, this_site: flag, fits: flag, note: text, state: text });
const ruleTestReading = object<RuleTestReading>({ device: text, adapter: text, address: text, encoding: text, at_ms: count, value: text });
const ruleTestCase = object<RuleTestCase>({ name: text, why: text, readings: list(ruleTestReading), expect: oneOf(['fires', 'quiet'] as const) });
const ruleTestResult = object<RuleTestResult>({ case: ruleTestCase, outcome: oneOf(['passed', 'failed', 'not_run'] as const), fired_at_ms: list(count), note: nullable(text) });
export const ruleMomentView = object<RuleMomentView>({ readings: list(ruleTestReading), truncated: flag });
export const ruleView = object<RuleView>({
  view: text,
  rule: ruleSummary,
  site: text,
  origin: oneOf(['ask', 'git', 'file'] as const),
  version: count,
  approved_by: nullable(text),
  asked: nullable(object({ sentence: text, by: text, at_ms: count })),
  when: list(ruleCard),
  only_if: list(ruleCard),
  then: list(ruleCard),
  would_have_fired: nullable(object({ days: count, at_ms: list(count) })),
  tests: list(ruleTestResult),
  proposed: nullable(object({ version: count, asked: text, before: list(diffLine), after: list(diffLine) })),
  versions: list(ruleVersion),
  git: nullable(object({ repo: text, branch: text, in_sync: flag, at_ms: count })),
  file: nullable(object({ path: text, text })),
  sites: list(siteFit),
});

const schemaSummary = object<SchemaSummary>({ id: text, title: text, template: text, signals: nullable(count), outputs: list(text), problem: nullable(text) });
export const schemasView = object<SchemasView>({ view: text, items: list(schemaSummary) });
export const schemaNamesView = object<SchemaNamesView>({ schema: schemaSummary, text, page: page(object<SchemaName>({ name: text, signal: signalRef })) });
export const signalNamesView = object<SignalNamesView>({ signal: signalRef, names: list(object({ schema: text, name: nullable(text) })) });
export const schemaDraftView = object<SchemaDraftView>({ sentence: text, state: oneOf(askStates), text: nullable(text), provider: nullable(text), elapsed_ms: count, problem: nullable(text) });

const dataValue: Decoder<DataValue> = (value, path) => {
  if (value === null || typeof value === 'string' || (typeof value === 'number' && Number.isFinite(value))) {
    return value;
  }
  throw new ShapeError(path);
};
const dataColumnView = object<DataColumnView>({ name: text, type: text, description: text });
const dataTableView = object<DataTableView>({ name: text, description: text, columns: list(dataColumnView) });
export const dataViewsView = object<DataViewsView>({ views: list(dataTableView), answer_rows: count, answer_bytes: count, time_ms: count, view_rows: count });
const dataFilledView = object<DataFilledView>({ view: text, rows: count, complete: flag });
export const dataAnswerView = object<DataAnswerView>({
  sql: text, digest: text, state: oneOf<DataQueryState>(['running', 'ready', 'refused']), refused: nullable(text),
  columns: list(text), rows: list(list(dataValue)), truncated: nullable(text), views: list(dataFilledView), elapsed_ms: count,
});
const askProviders: readonly AskProvider[] = ['off', 'claude', 'local', 'other'];
export const askSetupView = object<AskSetupView>({
  view: text,
  provider: oneOf(askProviders),
  ready: flag,
  reason: nullable(text),
  key_stored: flag,
  owner_steps: list(text),
  upload_bytes: count,
  upload_types: list(text),
  upload_per_question: count,
});
const packageGroups: readonly BundledPackageView['group'][] = ['plant', 'business', 'out'];
const installOutcomes: readonly InstallOutcome[] = ['waiting', 'installed', 'already_installed', 'refused', 'failed'];
export const packagesView = object<PackagesView>({
  view: text,
  bundled: list(object<BundledPackageView>({ id: text, title: (value, path) => (value === undefined ? '' : text(value, path)), version: text, group: oneOf(packageGroups), description: text, icon: list(text), tags: list(text), suggested: flag, installed: flag })),
  installing: flag,
  last: list(object<InstallResultView>({ id: text, result: oneOf(installOutcomes), reason: nullable(text) })),
});
export const uploadView = object<UploadView>({ digest: text, name: text, media_type: text, bytes: count, by: text, at_ms: count });

const contractView = object<ContractView>({
  languages: optionalTerms,
  language: (value, path) => value === undefined ? undefined : text(value, path),
  cite: text, base: text, digest: text, losses: list(text),
  lines: list(object<ContractLine>({ part: text, field: text, by: text })),
  // Absent from an engine older than table names: none named.
  tables: (value, path) => (value === undefined ? [] : list(object<ContractTable>({ role: text, name: text, by: text, why: nullable(text) }))(value, path)),
});
/** A fit is one of four states; each carries only its own fields. */
const fitView: Decoder<FitView> = (value, path) => {
  if (!isRecord(value)) {
    throw new ShapeError(path);
  }
  switch (value.state) {
    case 'takes_everything':
      return { state: 'takes_everything' };
    case 'loses':
      return { state: 'loses', parts: list(text)(value.parts, `${path}.parts`) };
    case 'cant_take':
      return { state: 'cant_take', why: text(value.why, `${path}.why`) };
    case 'unknown':
      return { state: 'unknown' };
    default:
      throw new ShapeError(`${path}.state`);
  }
};
export const outputArrivedView = object<OutputArrivedView>({
  output: text,
  items: list(object<ArrivedRow>({ place: text, text })),
  next: nullable(text),
  unavailable: nullable(text),
});
/** A source's verdict is one of three states; each carries only its own fields. */
const sourceVerdict: Decoder<SourceVerdict> = (value, path) => {
  if (!isRecord(value)) {
    throw new ShapeError(path);
  }
  switch (value.state) {
    case 'not_signed':
      return { state: 'not_signed' };
    case 'places_everything':
      return { state: 'places_everything' };
    case 'some_wait':
      return { state: 'some_wait', waiting: count(value.waiting, `${path}.waiting`) };
    default:
      throw new ShapeError(`${path}.state`);
  }
};
// A map's two sides, the same on an output and a source. Fields an older engine leaves out read as
// absent (the engine's own defaults).
const mapPart = object<MapPart>({ name: text, group: text, kind: absent(text, '') });
const mapField = object<MapField>({ name: text, kind: text, required: flag, object: absent(nullable(text), null), guess: absent(nullable(text), null) });
export const sourceCameInView = object<SourceCameInView>({
  source: text,
  items: list(object<CameInRow>({
    name: list(object<CameInPiece>({ text, field: nullable(text) })),
    value: nullable(text), unit: nullable(text), quality: nullable(text), at_ms: nullable(count),
  })),
  total: count, unavailable: nullable(text),
});
export const sourceContractsView = object<SourceContractsView>({
  sources: list(object<SourceContractView>({
    source: text, verdict: sourceVerdict,
    language_sample: absent<SourceContractView['language_sample']>(object<NonNullable<SourceContractView['language_sample']>>({
      parts: count, languages: list(object<{ language: string; matched: number }>({ language: text, matched: count })),
    }), undefined),
    rows: list(object<SourceMapRow>({ group: text, part: text, field: nullable(text), example: nullable(text), names: count, decided: flag })),
    contract: nullable(contractView), proposal: nullable(contractView),
    fields: list(mapField),
    parts: list(mapPart),
    placed: count, kept: count,
    broken: list(object<BrokenTag>({ name: text, why: text })),
    broken_total: count,
  })),
});
const languageGroup = oneOf<LanguageReviewRow['group']>(['equipment_class', 'signal_property', 'unit', 'link_kind']);
export const languagePacksView = object<LanguagePacksView>({
  packs: list(object<LanguagePackSummary>({
    language: text, outputs: list(text), coverage: list(object<LanguagePackSummary['coverage'][number]>({
      group: languageGroup, total: count, accepted: count, proposed: count,
    })),
  })),
});
export const wordsView = object<WordsView>({
  language: nullable(text),
  version: text,
  words: list(object<WordView>({ id: count, group: languageGroup, key: text, label: text })),
  next: nullable(count),
});
const languageWording = object<NonNullable<LanguageTermView['wording']>>({
  group: languageGroup, label: text, synonyms: list(text), base: flag, back: absent<string | undefined>(text, undefined),
  provenance: list(object<NonNullable<LanguageTermView['wording']>['provenance'][number]>({
    source: text, source_id: text, version: nullable(text), licence: text,
  })),
});

export const languageTermView = object<LanguageTermView>({
  language: text, id: count, wording: nullable(languageWording),
});

export const languageTermsPage = object<LanguageTermsPage>({
  revision: text, next: nullable(count), items: list(object<LanguageReviewRow>({
    id: count, group: languageGroup, base_label: text, candidates: list(languageWording), candidate_digests: list(text),
    confidence: oneOf(['sure', 'likely', 'unknown']), accepted: nullable(languageWording),
    acceptance: nullable(object<NonNullable<LanguageReviewRow['acceptance']>>({ by: text, at_ms: count })),
  })),
});

export const outputContractsView = object<OutputContractsView>({
  outputs: list(object<OutputContractView>({
    output: text, contract: nullable(contractView), fit: fitView, proposal: nullable(contractView), paused: nullable(text), paused_since_ms: nullable(count),
    unchecked: absent(list(object<UncheckedField>({ field: text, why: oneOf(['self_made', 'created'] as const) })), []),
    parts: list(mapPart),
    fields: list(mapField),
    objects: absent(list(object<MapObject>({ name: text, title: text, each: nullable(text), note: nullable(text) })), []),
    schema: absent(nullable(text), null),
    template: absent(nullable(text), null),
  })),
});
export const outputPreviewView = object<OutputPreviewView>({
  output: text, fit: fitView,
  items: list(object<PreviewItem>({ place: text, pieces: list(object<PreviewPiece>({ text, field: nullable(text), value: nullable(text) })) })),
  more: count, at_ms: nullable(count), unavailable: nullable(text),
});

const policyChange: Decoder<PolicyChange> = (value, path) => {
  if (!isRecord(value)) { throw new ShapeError(path); }
  switch (value.change) {
    case 'add_key': return { change: 'add_key', person: text(value.person, `${path}.person`), fingerprint: text(value.fingerprint, `${path}.fingerprint`) };
    case 'remove_key': return { change: 'remove_key', person: text(value.person, `${path}.person`), fingerprint: text(value.fingerprint, `${path}.fingerprint`) };
    case 'roles': return { change: 'roles', person: text(value.person, `${path}.person`), admin: flag(value.admin, `${path}.admin`), requests: flag(value.requests, `${path}.requests`), approves: list(text)(value.approves, `${path}.approves`) };
    case 'remove_person': return { change: 'remove_person', person: text(value.person, `${path}.person`) };
    case 'class': return { change: 'class', name: text(value.name, `${path}.name`), points: list(text)(value.points, `${path}.points`), approvers: count(value.approvers, `${path}.approvers`), weaker_tier: flag(value.weaker_tier, `${path}.weaker_tier`) };
    case 'remove_class': return { change: 'remove_class', name: text(value.name, `${path}.name`) };
    case 'setting': return { change: 'setting', name: text(value.name, `${path}.name`), value: text(value.value, `${path}.value`) };
    default: throw new ShapeError(path);
  }
};

/** Signed approvals: the policy the gateway sealed, its kill switch and the change waiting. */
export const approvalsView = object<ApprovalsView>({
  site: nullable(text), enrolled: flag, version: count, digest: nullable(text),
  people: list(object<ApprovalPerson>({ name: text, keys: list(object<ApprovalKey>({ credential: text, fingerprint: text })), admin: flag, requests: flag, approves: list(text) })),
  classes: list(object<ApprovalClass>({ name: text, points: list(text), approvers: count })),
  stopped: flag, clears_signed: count, clears_needed: count,
  recovery_open: flag, recovered_key: nullable(text), writes_blocked: flag,
  set_aside: count, last_set_aside: nullable(text), broken: nullable(text),
  proposal: nullable(object<ApprovalProposal>({ version: count, digest: text, changes: list(policyChange), signed_by: list(text), needed: count, first: flag, handed: flag })),
  you_admin: flag, inbox: flag,
});

const writeActions: readonly WriteAction[] = ['request', 'approve', 'refuse'];
const sealedBytes = object<SealedBytes>({ form: oneOf(['text', 'hex'] as const), shown: text });
const signed: Decoder<Signed> = (value, path) => {
  if (!isRecord(value)) { throw new ShapeError(path); }
  switch (value.kind) {
    case 'write': return {
      kind: 'write', action: oneOf(writeActions)(value.action, `${path}.action`), id: text(value.id, `${path}.id`), point: text(value.point, `${path}.point`), encoding: text(value.encoding, `${path}.encoding`),
      value: count(value.value, `${path}.value`), parameters: nullable(sealedBytes)(value.parameters, `${path}.parameters`), unit: nullable(text)(value.unit, `${path}.unit`), by: text(value.by, `${path}.by`),
      issued_at_ms: count(value.issued_at_ms, `${path}.issued_at_ms`), expires_at_ms: count(value.expires_at_ms, `${path}.expires_at_ms`), gateway_policy: text(value.gateway_policy, `${path}.gateway_policy`), approval_policy: text(value.approval_policy, `${path}.approval_policy`),
    };
    case 'key': return { kind: 'key', person: text(value.person, `${path}.person`) };
    case 'policy': return { kind: 'policy', version: count(value.version, `${path}.version`), changes: list(policyChange)(value.changes, `${path}.changes`) };
    case 'clear_kill': return { kind: 'clear_kill' };
    case 'acknowledge_recovery': return { kind: 'acknowledge_recovery', fingerprint: text(value.fingerprint, `${path}.fingerprint`) };
    case 'release': return { kind: 'release', point: text(value.point, `${path}.point`), kyubi: nullable(count)(value.kyubi, `${path}.kyubi`), other: count(value.other, `${path}.other`), unit: nullable(text)(value.unit, `${path}.unit`), seen_at_ms: count(value.seen_at_ms, `${path}.seen_at_ms`) };
    case 'commission': return { kind: 'commission', point: text(value.point, `${path}.point`) };
    default: throw new ShapeError(path);
  }
};

/** What one touch of a security key signs. */
export const signing = object<Signing>({
  challenge: text, site: text, keys: list(text),
  register: nullable(object<{ readonly name: string; readonly handle: string }>({ name: text, handle: text })),
  what: signed, digest: text,
});

// PROTOTYPE (main-work/setup-prototype): set-up's Plant knowledge and Connect a system.
export const plantKnowledgeView = object<PlantKnowledgeView>({
  phase: oneOf(['empty', 'reading', 'confirmed', 'words']),
  readers: list(object<KnowledgeReader>({ kind: text, formats: text })),
  files: list(object<KnowledgeFile>({ name: text, bytes: count, pages: nullable(count), kind: text, found: nullable(text), percent: nullable(count), refused: nullable(object<KnowledgeRefusal>({ reason: text, fix: text })) })),
  areas: list(object<KnowledgeArea>({ name: text, machines: count, not_listed: count, tags: count })),
  machines: list(object<KnowledgeMachine>({ area: text, name: text, kind: text, sure: flag, from: text, note: nullable(text), why: nullable(text) })),
  connections: count,
  confirmed: nullable(object<KnowledgeConfirmed>({ by: text, at_ms: count, machines: count })),
  said: nullable(text),
  proposals: list(object<KnowledgeProposal>({ id: text, part: text, line: text, evidence: text, note: nullable(text), sure: flag })),
  later: list(object<KnowledgeLater>({ label: text, text })),
  digest: text,
});
const connectChoice = object<ConnectChoice>({ id: text, label: text, line: text });
const linkState = oneOf(['confirmed', 'open', 'unresolved']);
export const connectSystemView = object<ConnectSystemView>({
  categories: list(connectChoice), transports: list(connectChoice), profiles: list(connectChoice),
  fields: list(setupField),
  stores: flag,
  reached: nullable(object<ConnectReached>({ at_ms: count, answered_ms: count, found: text, can: text, warning: nullable(text) })),
  links: list(object<ConnectLink>({
    id: text, group: text, kyubi: nullable(text), kyubi_kind: text, direction: oneOf(['in', 'out', 'both']),
    system: nullable(text), system_id: nullable(text), percent: nullable(count), evidence: text, state: linkState, by: nullable(text),
  })),
  tables: nullable(object<ConnectTables>({
    schema: text, format: text,
    create: list(object<ConnectColumn>({ table: text, column: text, type: text, holds: text })),
    existing: list(object<ConnectFit>({
      id: text, table: text, table_found: flag, field: text, field_type: text, column: nullable(text), column_type: nullable(text),
      fits: flag, why: nullable(text), example: nullable(text), percent: nullable(count), state: linkState,
    })),
  })),
  dry_run: nullable(object<ConnectTry>({ title: text, line: text, rows: list(object<ConnectTryRow>({ name: text, field: text, value: nullable(text), from: text, open: flag })), steps: list(text) })),
  digest: text,
});
