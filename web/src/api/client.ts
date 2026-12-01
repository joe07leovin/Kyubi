// The API layer: the only code that talks to the engine. Same origin only; the person's token
// is sent as a bearer header and never stored beyond this browser tab.
import * as d from './decode';
import type {
  KeyAnswer,
  Signing,
  SchemaCheck,
  TagPatternRequest,
  TagPatternView,
  SyntaxContext,
  SyntaxView,
  SchemaPreview,
  SchemaChange,
  SchemaDraftView,
  DataAnswerView,
  DataViewsView,
  AskProvider,
  AskSetupView,
  PackagesView,
  LanguageDecision, LanguagePacksView, WordsView, LanguageTermsQuery, LanguageTermsPage, LanguageTermView,
  OutputContractsView,
  SourceContractsView,
  SourceCameInView,
  OutputPreviewView,
  PreviewLine,
  OutputArrivedView,
  UploadView,
  SchemaNamesView,
  SchemasView,
  SignalNamesView,
  SignalRef,
  RuntimeView,
  MeasuresView, MachinesView,
  ErrorCode,
  JobHandle,
  AskDraftView,
  LookQuery,
  MappingEdit,
  PageRequest,
  PlantView,
  Progress,
  ReadingsView,
  TrendQuery,
  TrendView,
  Review,
  ScreenSettings,
  SetupChoices,
  FlowsView,
  KeptView,
  WritesView,
  DocumentsView,
  DocumentFileView,
  DocumentDrawingView,
  MachineKindProposalsView,
  DocumentUpload,
  DocumentUploaded,
  LearningView,
  LearningChange,
  WriteChange,
  SetupDraftView,
  SetupEdit,
  SourcesView,
  ViewerView,
  UnknownWord,
  Page,
  UnsureView,
  NameGroupsView,
  RuleChange,
  RulesView,
  RuleView,
  RuleMomentView,
  KindProposalsView,
  RelationshipsView,
  LinkProposalsView,
  LinkDraftView,
  PlantKnowledgeView, KnowledgeChange, ConnectSystemView, ConnectChange, Direction,
  RelationshipChange,
} from './types';

/** The engine did not answer at all: Kyubi is stopped or the network is down. */
export class Unreachable extends Error {
  constructor() {
    super('unreachable');
    this.name = 'Unreachable';
  }
}

/** The engine answered with a fixed refusal. */
export class Refused extends Error {
  /** For a stated reason: the engine's stable code and its one plain sentence. */
  constructor(readonly code: ErrorCode, readonly reason: string | null = null, readonly said: string | null = null) {
    super(code);
    this.name = 'Refused';
  }
}

export type Fetch = (input: string, init: RequestInit) => Promise<Response>;

export class Client {
  constructor(
    private readonly token: string,
    private readonly fetcher: Fetch = (input, init) => fetch(input, init),
  ) {}

  // The door refuses a caller's calls above its per-caller limit, so the page never has more in
  // flight than the door said (screens.calls_at_once). The page's first call asks the door for
  // that number; nothing is held back before the door has said it.
  private allowed = Number.POSITIVE_INFINITY;
  private flying = 0;
  private readonly waiting: (() => void)[] = [];

  /** Waits for a free place; a call given up while it waits leaves the line and never reaches the door. */
  private enter(signal: AbortSignal | null): Promise<void> {
    if (this.flying < this.allowed) { this.flying += 1; return Promise.resolve(); }
    return new Promise<void>((resolve, reject) => {
      const start = () => { signal?.removeEventListener('abort', leave); resolve(); };
      const leave = () => {
        const at = this.waiting.indexOf(start);
        if (at >= 0) { this.waiting.splice(at, 1); }
        reject(new Unreachable());
      };
      if (signal?.aborted === true) { reject(new Unreachable()); return; }
      signal?.addEventListener('abort', leave, { once: true });
      this.waiting.push(start);
    });
  }

  /** Hands the place to the next waiting call, or frees it. */
  private leave(): void {
    const next = this.waiting.length > 0 && this.flying <= this.allowed ? this.waiting.shift() : undefined;
    if (next === undefined) { this.flying -= 1; return; }
    next();
  }

  private async call<T>(path: string, body: unknown, decoder: (v: unknown) => T, signal: AbortSignal | null = null): Promise<T> {
    await this.enter(signal);
    try {
      return await this.send(path, body, decoder, signal);
    } finally {
      this.leave();
    }
  }

  private async send<T>(path: string, body: unknown, decoder: (v: unknown) => T, signal: AbortSignal | null): Promise<T> {
    let response: Response;
    try {
      response = await this.fetcher(path, {
        method: 'POST',
        headers: { Authorization: `Bearer ${this.token}`, 'Content-Type': 'application/json' },
        body: JSON.stringify(body),
        credentials: 'omit',
        cache: 'no-store',
        signal,
      });
    } catch {
      throw new Unreachable();
    }
    let value: unknown;
    try {
      value = await response.json();
    } catch {
      throw new Unreachable();
    }
    if (!response.ok) {
      const refused = d.decode(d.refusal, value);
      throw new Refused(refused.error, refused.code, refused.message);
    }
    return decoder(value);
  }

  private look<T>(query: LookQuery, decoder: Parameters<typeof d.decode<T>>[0], signal: AbortSignal | null): Promise<T> {
    return this.call('/v1/look', query, (v) => d.decode(decoder, v), signal);
  }

  // Every look takes the signal of the screen that asked, so a screen that gives up on a slow
  // answer (or closes) cancels the call instead of leaving it open.

  status(signal: AbortSignal | null = null): Promise<RuntimeView> {
    return this.look({ operation: 'status' }, d.runtimeView, signal);
  }

  async screens(signal: AbortSignal | null = null): Promise<ScreenSettings> {
    const settings = await this.look({ operation: 'screens' }, d.screenSettings, signal);
    this.allowed = settings.calls_at_once;
    // Calls that queued while only one was allowed start now, up to the door's number.
    while (this.flying < this.allowed) {
      const next = this.waiting.shift();
      if (next === undefined) { break; }
      this.flying += 1;
      next();
    }
    return settings;
  }

  sources(signal: AbortSignal | null = null): Promise<SourcesView> {
    return this.look({ operation: 'sources' }, d.sourcesView, signal);
  }

  readings(page: PageRequest, signal: AbortSignal | null = null, source: string | null = null): Promise<ReadingsView> {
    return this.look({ operation: 'readings', source, ...page }, d.readingsView, signal);
  }

  /** Downsampled history of named signals, from the trend read side. */
  trend(query: TrendQuery, signal: AbortSignal | null = null): Promise<TrendView> {
    return this.look({ operation: 'trend', ...query }, d.trendView, signal);
  }

  plant(parent: string | null, page: PageRequest, signal: AbortSignal | null = null): Promise<PlantView> {
    return this.look({ operation: 'plant', parent, ...page }, d.plantView, signal);
  }

  machines(page: PageRequest, signal: AbortSignal | null = null): Promise<MachinesView> {
    return this.look({ operation: 'machines', ...page }, d.machinesView, signal);
  }
  measures(parent: string, page: PageRequest, signal: AbortSignal | null = null): Promise<MeasuresView> {
    return this.look({ operation: 'measures', parent, ...page }, d.measuresView, signal);
  }

  /** One machine's relationships and its kind's rules. */
  relationships(machine: string, signal: AbortSignal | null = null): Promise<RelationshipsView> {
    return this.look({ operation: 'relationships', machine }, d.relationshipsView, signal);
  }

  /** Every tag still to name, grouped: Sure, Likely groups, Unknown (biggest machine first). */
  nameGroups(limit: number, signal: AbortSignal | null = null): Promise<NameGroupsView> {
    return this.look({ operation: 'name_groups', limit }, d.nameGroupsView, signal);
  }

  unsure(page: PageRequest, signal: AbortSignal | null = null): Promise<UnsureView> {
    return this.look({ operation: 'unsure', ...page }, d.unsureView, signal);
  }

  /** Site › Tags: the naming pattern and a page of tags. */
  tagPattern(request: TagPatternRequest, signal: AbortSignal | null = null): Promise<TagPatternView> {
    return this.look({ operation: 'tag_pattern', ...request }, d.tagPatternView, signal);
  }

  /** A text checked against its place's grammar, with what may come next at the cursor. */
  syntaxCheck(text: string, context: SyntaxContext, cursor: number, signal: AbortSignal | null = null): Promise<SyntaxView> {
    return this.look({ operation: 'syntax_check', text, context, cursor }, d.syntaxView, signal);
  }

  unknownWords(page: PageRequest, signal: AbortSignal | null = null): Promise<Page<UnknownWord>> {
    return this.look({ operation: 'unknown_words', ...page }, d.unknownWords, signal);
  }

  viewer(signal: AbortSignal | null = null): Promise<ViewerView> {
    return this.look({ operation: 'viewer' }, d.viewerView, signal);
  }

  writes(signal: AbortSignal | null = null): Promise<WritesView> {
    return this.look({ operation: 'writes' }, d.writesView, signal);
  }

  /** One kept document as a file a person reads: its machines and a page of its findings, copies folded. */
  documentFile(version: string, search: string | null, after: number, limit: number, signal: AbortSignal | null = null): Promise<DocumentFileView> {
    return this.look({ operation: 'document_file', version, search, after, limit }, d.documentFileView, signal);
  }

  /** One kept document drawn as a diagram by the engine. */
  documentDrawing(version: string, signal: AbortSignal | null = null): Promise<DocumentDrawingView> {
    return this.look({ operation: 'document_drawing', version }, d.documentDrawingView, signal);
  }

  documents(search: string | null, limit: number, signal: AbortSignal | null = null): Promise<DocumentsView> {
    return this.look({ operation: 'documents', search, limit }, d.documentsView, signal);
  }

  /** Confirm or decline a document version's findings, on the view they were shown on. */
  /** The one upload flow: the file goes into the document store; filing is proposed on it. */
  uploadDocument(upload: DocumentUpload): Promise<DocumentUploaded> {
    return this.call('/v1/documents/upload', upload, (v) => d.decode(d.documentUploaded, v));
  }

  /** The kinds Kyubi proposes for machines from their evidence. */
  machineKindProposals(limit: number, signal: AbortSignal | null = null): Promise<MachineKindProposalsView> {
    return this.look({ operation: 'machine_kind_proposals', limit }, d.machineKindProposalsView, signal);
  }

  /** Decline a machine's proposed kind, on the proposals it was shown on. */
  reviewKindDecline(view: string, machine: string): Promise<Review> {
    return this.call(
      '/v1/context/review',
      { resource: 'model', candidate: { id: `kinds.decline.${machine}`, digest: view } },
      (v) => d.decode(d.reviewResult, v),
    );
  }

  /** Confirm or decline a site rule proposed from confirmed kinds, on the proposals it was shown on. */
  reviewKindRule(view: string, code: string, confirm: boolean): Promise<Review> {
    return this.call(
      '/v1/context/review',
      { resource: 'model', candidate: { id: `kinds.rule.${confirm ? 'confirm' : 'decline'}.${code}`, digest: view } },
      (v) => d.decode(d.reviewResult, v),
    );
  }

  /** The relations between machines waiting for a person. */
  kindProposals(signal: AbortSignal | null = null): Promise<KindProposalsView> {
    return this.look({ operation: 'kind_proposals' }, d.kindProposalsView, signal);
  }

  linkProposals(signal: AbortSignal | null = null): Promise<LinkProposalsView> {
    return this.look({ operation: 'link_proposals' }, d.linkProposalsView, signal);
  }

  /** A sentence read as a relation between two machines, with the packs' words. */
  linkDraft(sentence: string, signal: AbortSignal | null = null): Promise<LinkDraftView> {
    return this.look({ operation: 'link_draft', sentence }, d.linkDraftView, signal);
  }

  /** Propose or decide a relation, made on the proposals with digest `view`. */
  reviewRelationship(view: string, change: RelationshipChange): Promise<Review> {
    return this.call(
      '/v1/context/review',
      { resource: 'model', candidate: { id: 'relationships', digest: view }, relationship: change },
      (v) => d.decode(d.reviewResult, v),
    );
  }

  reviewLanguage(revision: string, language: LanguageDecision): Promise<Review> {
    return this.call(
      '/v1/context/review',
      { resource: 'model', candidate: { id: 'languages', digest: revision }, language },
      (v) => d.decode(d.reviewResult, v),
    );
  }

  reviewDocument(view: string, version: string, confirmed: boolean): Promise<Review> {
    return this.call(
      '/v1/context/review',
      { resource: 'model', candidate: { id: `documents.${confirmed ? 'confirm' : 'decline'}.${version}`, digest: view } },
      (v) => d.decode(d.reviewResult, v),
    );
  }

  kept(signal: AbortSignal | null = null): Promise<KeptView> {
    return this.look({ operation: 'kept' }, d.keptView, signal);
  }

  flows(signal: AbortSignal | null = null): Promise<FlowsView> {
    return this.look({ operation: 'flows' }, d.flowsView, signal);
  }

  /** Check a schema pack a person wants to upload: its id, or why a site cannot use it. */
  schemaCheck(text: string, signal: AbortSignal | null = null): Promise<SchemaCheck> {
    return this.look({ operation: 'schema_check', text }, d.schemaCheck, signal);
  }

  /** A schema pack's structure and one sample signal as published; `levels` when customised. */
  schemaPreview(pack: string, levels: readonly string[] | null, site: string | null, signal: AbortSignal | null = null): Promise<SchemaPreview> {
    return this.look({ operation: 'schema_preview', pack, levels, site }, d.schemaPreview, signal);
  }

  setupChoices(signal: AbortSignal | null = null): Promise<SetupChoices> {
    return this.look({ operation: 'setup_choices' }, d.setupChoices, signal);
  }

  /** PROTOTYPE: what set-up's Plant knowledge step has read and proposes. */
  plantKnowledge(signal: AbortSignal | null = null): Promise<PlantKnowledgeView> {
    return this.look({ operation: 'plant_knowledge' }, d.plantKnowledgeView, signal);
  }

  /** PROTOTYPE: one change to Plant knowledge (no documents, confirm, describe); the view after it. */
  knowledgeChange(change: KnowledgeChange): Promise<PlantKnowledgeView> {
    return this.call('/v1/set-up/knowledge', change, (v) => d.decode(d.plantKnowledgeView, v));
  }

  /** PROTOTYPE: connecting a business system: the choices so far and what they offer. */
  connectSystem(query: { readonly direction: Direction; readonly category: string | null; readonly transport: string | null; readonly profile: string | null }, signal: AbortSignal | null = null): Promise<ConnectSystemView> {
    return this.look({ operation: 'connect_system', ...query }, d.connectSystemView, signal);
  }

  /** PROTOTYPE: one change while connecting a system (connect, a link decided, add to the draft). */
  connectChange(change: ConnectChange): Promise<ConnectSystemView> {
    return this.call('/v1/set-up/connect', change, (v) => d.decode(d.connectSystemView, v));
  }

  setupDraft(signal: AbortSignal | null = null): Promise<SetupDraftView> {
    return this.look({ operation: 'setup_draft' }, d.setupDraftView, signal);
  }

  /** Ask: start drafting a rule from a sentence; the draft is this caller's job. */
  askStart(sentence: string, attachments: readonly string[] = []): Promise<JobHandle> {
    const body = attachments.length === 0 ? { sentence } : { sentence, attachments };
    return this.call('/v1/ask/start', body, (v) => d.decode(d.jobHandle, v));
  }

  /** The draft as it stands: the cards so far, then checked or why not. */
  askDraft(job: string, signal: AbortSignal | null = null): Promise<AskDraftView> {
    return this.call('/v1/ask/draft', { id: job }, (v) => d.decode(d.askDraftView, v), signal);
  }

  /** Keep a checked draft for approval; it does not run. */
  askKeep(job: string): Promise<AskDraftView> {
    return this.call('/v1/ask/keep', { id: job }, (v) => d.decode(d.askDraftView, v));
  }

  rules(signal: AbortSignal | null = null): Promise<RulesView> {
    return this.look({ operation: 'rules' }, d.rulesView, signal);
  }

  rule(id: string, signal: AbortSignal | null = null): Promise<RuleView> {
    return this.look({ operation: 'rule', id }, d.ruleView, signal);
  }

  /** The readings Kyubi kept between two times, to copy into a rule test. */
  ruleMoment(fromMs: number, toMs: number, signal: AbortSignal | null = null): Promise<RuleMomentView> {
    return this.look({ operation: 'rule_moment', from_ms: fromMs, to_ms: toMs }, d.ruleMomentView, signal);
  }

  schemas(signal: AbortSignal | null = null): Promise<SchemasView> {
    return this.look({ operation: 'schemas' }, d.schemasView, signal);
  }

  schema(id: string, page: PageRequest, signal: AbortSignal | null = null): Promise<SchemaNamesView> {
    return this.look({ operation: 'schema', id, ...page }, d.schemaNamesView, signal);
  }

  /** One signal's name in every schema. */
  signalNames(ref: SignalRef, signal: AbortSignal | null = null): Promise<SignalNamesView> {
    return this.look({ operation: 'signal_names', signal: ref }, d.signalNamesView, signal);
  }

  /** Draft one set-up field's value from a sentence (a field its package lets Kyubi draft). */
  askFieldStart(connection: string, field: string, sentence: string): Promise<JobHandle> {
    return this.call('/v1/set-up/ask/start', { connection, field, sentence }, (v) => d.decode(d.jobHandle, v));
  }

  askFieldDraft(job: string, signal: AbortSignal | null = null): Promise<SchemaDraftView> {
    return this.call('/v1/set-up/ask/draft', { id: job }, (v) => d.decode(d.schemaDraftView, v), signal);
  }

  /** Ask the data: the views a query may read and how far one may go. */
  dataViews(signal: AbortSignal | null = null): Promise<DataViewsView> {
    return this.call('/v1/data/views', {}, (v) => d.decode(d.dataViewsView, v), signal);
  }

  /** Run one read-only query over the views; it is on record before it runs. */
  dataRun(sql: string): Promise<JobHandle> {
    return this.call('/v1/data/run', { sql }, (v) => d.decode(d.jobHandle, v));
  }

  dataAnswer(job: string, signal: AbortSignal | null = null): Promise<DataAnswerView> {
    return this.call('/v1/data/answer', { id: job }, (v) => d.decode(d.dataAnswerView, v), signal);
  }

  /** Draft a query from a sentence; it is only shown, a person runs it. */
  askDataStart(sentence: string): Promise<JobHandle> {
    return this.call('/v1/data/ask/start', { sentence }, (v) => d.decode(d.jobHandle, v));
  }

  askDataDraft(job: string, signal: AbortSignal | null = null): Promise<SchemaDraftView> {
    return this.call('/v1/data/ask/draft', { id: job }, (v) => d.decode(d.schemaDraftView, v), signal);
  }

  /** Which provider Ask uses, and why it cannot answer. */
  askSetup(signal: AbortSignal | null = null): Promise<AskSetupView> {
    return this.look({ operation: 'ask_setup' }, d.askSetupView, signal);
  }

  /** Review choosing Ask's provider on the view it was made on; a Claude key goes to the store only. */
  reviewAskSetup(view: string, provider: AskProvider, key: string | null): Promise<Review> {
    const body = key === null ? { view, provider } : { view, provider, key };
    return this.call('/v1/ask/setup/review', body, (v) => d.decode(d.reviewResult, v));
  }

  applyAskSetup(review: Review): Promise<JobHandle> {
    return this.call('/v1/ask/setup/apply', { digest: review.digest, approvals: [] }, (v) => d.decode(d.jobHandle, v));
  }

  /** Every output's mapping contract: its map, lines, fit, proposal and pause. */
  outputArrived(output: string, after: string | null, signal: AbortSignal | null = null): Promise<OutputArrivedView> {
    return this.look({ operation: 'output_arrived', output, ...(after === null ? {} : { after }) }, d.outputArrivedView, signal);
  }
  /** Will send under `lines` (the map as shown, signed or not): rendered by the output's own
   * delivering code for the newest readings, nothing sent; asked on request, never polled. */
  outputPreview(output: string, lines: readonly PreviewLine[], signal: AbortSignal | null = null): Promise<OutputPreviewView> {
    return this.look({ operation: 'output_preview', output, lines }, d.outputPreviewView, signal);
  }
  languagePacks(signal: AbortSignal | null = null): Promise<LanguagePacksView> {
    return this.look({ operation: 'language_packs' }, d.languagePacksView, signal);
  }
  /** One bounded page of every meaning's label in the site's language (the one source of the words
   * screens show); no words at all when `known` is still the current version. */
  words(page: { readonly after: number | null; readonly limit: number; readonly known: string | null }, signal: AbortSignal | null = null): Promise<WordsView> {
    return this.look({ operation: 'words', ...page }, d.wordsView, signal);
  }
  languageTerms(query: LanguageTermsQuery, signal: AbortSignal | null = null): Promise<LanguageTermsPage> {
    return this.look({ operation: 'language_terms', ...query }, d.languageTermsPage, signal);
  }
  languageTerm(language: string, id: number, signal: AbortSignal | null = null): Promise<LanguageTermView> {
    return this.look({ operation: 'language_term', language, id }, d.languageTermView, signal);
  }
  outputContracts(signal: AbortSignal | null = null): Promise<OutputContractsView> {
    return this.look({ operation: 'output_contracts' }, d.outputContractsView, signal);
  }
  /** Every source's inbound contract: its map rows, verdict, proposal and the tags it does not read. */
  sourceContracts(signal: AbortSignal | null = null): Promise<SourceContractsView> {
    return this.look({ operation: 'source_contracts' }, d.sourceContractsView, signal);
  }
  /** What came in from one source: its newest records as received, before any mapping. */
  sourceCameIn(source: string, signal: AbortSignal | null = null): Promise<SourceCameInView> {
    return this.look({ operation: 'source_came_in', source }, d.sourceCameInView, signal);
  }

  /** The packages that came with Kyubi and which are installed (the installers install them). */
  packages(signal: AbortSignal | null = null): Promise<PackagesView> {
    return this.look({ operation: 'packages' }, d.packagesView, signal);
  }

  /** Keep a text file for the document store; Ask can send it with a question. */
  upload(name: string, mediaType: string, text: string): Promise<UploadView> {
    return this.call('/v1/uploads', { name, media_type: mediaType, text }, (v) => d.decode(d.uploadView, v));
  }

  /** Draft a schema from a sentence; the draft is kept only when a person saves it. */
  askSchemaStart(sentence: string): Promise<JobHandle> {
    return this.call('/v1/schemas/ask/start', { sentence }, (v) => d.decode(d.jobHandle, v));
  }

  askSchemaDraft(job: string, signal: AbortSignal | null = null): Promise<SchemaDraftView> {
    return this.call('/v1/schemas/ask/draft', { id: job }, (v) => d.decode(d.schemaDraftView, v), signal);
  }

  /** Review adding, editing or removing a schema on the schemas view it was made on. */
  reviewSchema(view: string, id: string, change: SchemaChange): Promise<Review> {
    return this.call('/v1/schemas/review', { candidate: { id, digest: view }, change }, (v) => d.decode(d.reviewResult, v));
  }

  applySchema(review: Review): Promise<JobHandle> {
    return this.call('/v1/schemas/apply', { digest: review.digest, approvals: [] }, (v) => d.decode(d.jobHandle, v));
  }

  learning(signal: AbortSignal | null = null): Promise<LearningView> {
    return this.look({ operation: 'learning' }, d.learningView, signal);
  }

  /** Review training a pack's next version, or approving or refusing a version, on the view it was made on. */
  reviewLearning(view: string, resource: 'pack' | 'model', id: string, change: LearningChange): Promise<Review> {
    return this.call('/v1/learning/review', { resource, candidate: { id, digest: view }, change }, (v) => d.decode(d.reviewResult, v));
  }

  applyLearning(review: Review): Promise<JobHandle> {
    return this.call('/v1/learning/apply', { digest: review.digest, approvals: [] }, (v) => d.decode(d.jobHandle, v));
  }

  /** Review a change to one rule on the view it was made on; applied like every other change. */
  /** A write asked for, approved or refused, on the gateway policy the person saw; a key, policy or
   * kill-switch change names `approvals` and the approval policy (or the waiting change) seen. */
  reviewWrite(policy: string, id: string, change: WriteChange, signal: AbortSignal | null = null): Promise<Review & { readonly command_id: string | null; readonly signing: Signing | null }> {
    return this.call('/v1/writes/review', { resource: 'write', candidate: { id, digest: policy }, change }, (v) => d.decode(d.writeReviewResult, v), signal);
  }

  /** Apply a reviewed write change with the security key's answer to its challenge, when it has one. */
  applyWrite(review: Review, signature: KeyAnswer | null = null, signal: AbortSignal | null = null): Promise<JobHandle> {
    return this.call('/v1/writes/apply', signature === null ? { digest: review.digest, approvals: [] } : { digest: review.digest, approvals: [], signature }, (v) => d.decode(d.jobHandle, v), signal);
  }

  reviewRule(view: string, id: string, change: RuleChange): Promise<Review> {
    return this.call('/v1/rules/review', { resource: 'rule', candidate: { id, digest: view }, change }, (v) => d.decode(d.reviewResult, v));
  }

  applyRule(review: Review): Promise<JobHandle> {
    return this.call('/v1/rules/apply', { digest: review.digest, approvals: [] }, (v) => d.decode(d.jobHandle, v));
  }

  /** Review an edit on the set-up draft it was made on; a stale draft is refused with `conflict`. */
  reviewSetup(view: string, edit: SetupEdit): Promise<Review> {
    return this.call(
      '/v1/set-up/review',
      { resource: 'draft', candidate: { id: 'setup-draft', digest: view }, edit },
      (v) => d.decode(d.reviewResult, v),
    );
  }

  applySetup(review: Review): Promise<JobHandle> {
    return this.call('/v1/set-up/apply', { digest: review.digest, approvals: [] }, (v) =>
      d.decode(d.jobHandle, v),
    );
  }

  /** Review an edit on the view it was made on; a stale view is refused with `conflict`. */
  review(view: string, edit: MappingEdit): Promise<Review> {
    return this.call(
      '/v1/context/review',
      { resource: 'mapping', candidate: { id: 'mapping', digest: view }, edit },
      (v) => d.decode(d.reviewResult, v),
    );
  }

  apply(review: Review): Promise<JobHandle> {
    return this.call('/v1/context/apply', { digest: review.digest, approvals: [] }, (v) =>
      d.decode(d.jobHandle, v),
    );
  }

  progress(job: JobHandle, signal: AbortSignal | null = null): Promise<Progress> {
    return this.call('/v1/jobs/progress', job, (v) => d.decode(d.progress, v), signal);
  }
}
