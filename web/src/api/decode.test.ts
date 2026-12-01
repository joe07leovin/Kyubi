// The other half of the Rust test `web_contract_samples_match`: every sample the engine's
// types produce is decoded here, and every request this client sends equals the engine's own.
import { describe, expect, it } from 'vitest';
import { fakeEngine, ok } from '../test/fakeEngine';
import { Client } from './client';
import type { MappingEdit, RelationshipChange, RuleChange, SchemaChange } from './types';
import contract from './contract.json';
import * as d from './decode';

describe('the engine contract', () => {
  it('decodes declared list shapes and refuses incomplete or unrecognized declarations', () => {
    const choices = (kind: unknown) => ({ schemas: [], templates: [], collector: null, adapters: [{
      direction: 'in', id: 'reader', version: '1', presentation: null,
      setup: { label: 'Reader', description: '', fields: [{ id: 'x', label: 'Values', help: 'Werte', required: true, max_bytes: 128, default: '[]', draft: null, essential: true, kind }] },
    }] });
    for (const element of ['string', 'object']) {
      for (const unique of [true, false]) {
        const kind = { type: 'list', element, unique };
        expect(d.decode(d.setupChoices, choices(kind)).adapters[0]?.setup.fields[0]?.kind).toEqual(kind);
      }
    }
    for (const kind of [
      { type: 'list', element: 'integer', unique: true },
      { type: 'list', element: null, unique: true },
      { type: 'list', unique: true },
      { type: 'list', element: 'string' },
      { type: 'list', element: 'string', unique: 'true' },
      { type: 'list', element: 'string', unique: null },
    ]) {
      expect(() => d.decode(d.setupChoices, choices(kind))).toThrow(d.ShapeError);
    }
  });

  it('has exactly the error codes the engine has', () => {
    expect([...d.errorCodes].sort()).toEqual([...contract.errors, 'refused'].sort());
  });
  it('reads an invitation with its code and expiry, and refuses any other reply', () => {
    expect(d.decode(d.invitation, { outcome: 'invitation', code: 'abc', expires_at: 1234 })).toEqual({ code: 'abc', expires_at: 1234 });
    for (const wrong of [{ outcome: 'recorded' }, { outcome: 'invitation', code: 'abc' }, { outcome: 'invitation', code: 1, expires_at: 1 }, { outcome: 'invitation', code: 'abc', expires_at: 'soon' }, null]) {
      expect(() => d.decode(d.invitation, wrong)).toThrow(d.ShapeError);
    }
  });
  it('reads a stated reason: its code and plain sentence, and as a job\'s failure', () => {
    expect(d.decode(d.refusal, contract.refusal)).toEqual({ error: 'refused', code: 'required_level_empty', message: contract.refusal.message });
    expect(contract.reasons.length).toBeGreaterThan(0);
    expect(d.decode(d.progress, contract.failed)).toEqual({ state: 'failed', error: 'refused', reason: 'not_placed' });
  });
  it('decodes every view the engine sends', () => {
    expect(d.decode(d.screenSettings, contract.screens).page_items).toBe(contract.screens.page_items);
    expect(d.decode(d.sourcesView, contract.sources).sources.map((s) => s.state)).toEqual(['up', 'stale', 'retrying', 'stopped', 'unknown']);
    expect(d.decode(d.sourcesView, contract.sources).sources[0]?.profile?.adapter).toBe('independent-adapter');
    expect(d.decode(d.sourcesView, contract.sources).overview.outputs[0]?.backlog).toBe(0);
    expect(d.decode(d.readingsView, contract.readings).page.items[1]?.gap?.cause).toBe('disconnected');
    expect(d.decode(d.plantView, contract.plant).unmapped.not_in_mapping).toBe(contract.plant.unmapped.not_in_mapping);
    expect(d.decode(d.machinesView, contract.machines).page.items[0]?.place).toBe('Packaging');
    expect(d.decode(d.measuresView, contract.measures).page.items[0]?.reading?.value).toBe('41');
    expect(d.decode(d.unsureView, contract.unsure).page.items[0]?.problems).toEqual(contract.unsure.page.items[0]?.problems);
    const groups = d.decode(d.nameGroupsView, contract.name_groups);
    expect(groups.likely[0]?.by).toBe('pattern');
    expect(groups.unknown[0]?.machine_tags).toBe(4);
    const named = d.decode(d.unsureView, contract.unsure);
    expect(named.evidence).toEqual(contract.unsure.evidence);
    expect(named.page.items[0]).toEqual(contract.unsure.page.items[0]);
    expect(d.decode(d.unknownWords, contract.unknown_words).items[0]?.word).toBe('glorbinator');
    expect(d.decode(d.reviewResult, contract.review).digest).toBe(contract.review.value.digest);
    expect(d.decode(d.jobHandle, contract.job).id).toBe('change-1');
    expect(contract.ask_drafts.map((draft) => d.decode(d.askDraftView, draft).state)).toEqual(['drafting', 'ready', 'failed']);
    expect(contract.setup_drafts.map((v) => d.decode(d.setupDraftView, v).draft.site_name)).toEqual([null, 'Cork packaging']);
    expect(d.decode(d.setupDraftView, contract.setup_drafts[1]).draft.changed?.by).toBe('engineer');
    expect(contract.progress.map((p) => d.decode(d.progress, p).state)).toEqual(['queued', 'running', 'complete', 'failed']);
    expect(d.decode(d.rulesView, contract.rules).items.map((r) => r.state)).toEqual(['running', 'draft', 'waiting']);
    expect(d.decode(d.rulesView, contract.rules).items[2]?.waiting_for).toEqual(['PT-205']);
    const rule = d.decode(d.ruleView, contract.rule);
    expect(rule.sites[0]?.box).toBe('edge-1');
    expect(rule.proposed?.after[0]?.was).toBe('temperature is above 80 °C');
    expect(rule.when[0]?.now).toBeNull();
    expect(rule.tests.map((t) => t.outcome)).toEqual(['passed', 'not_run']);
    expect(rule.tests[0]?.case.readings[0]?.value).toBe('82.5');
    expect(d.decode(d.ruleMomentView, contract.rule_moment).truncated).toBe(true);
    const flows = d.decode(d.flowsView, contract.flows);
    expect(flows.sources[0]?.reconnects_24h).toBe(2);
    expect(flows.outputs[0]?.sends.targets[0]?.value).toBe('plant/cork');
    expect(contract.kept.map((k) => d.decode(d.keptView, k).check.state)).toEqual(['holds', 'broken', 'empty']);
    expect(d.decode(d.keptView, contract.kept[0]).head?.id).toBe(3);
    const documents = d.decode(d.documentsView, contract.documents);
    expect(documents.documents[0]?.findings[0]?.page).toBe(2);
    expect(documents.passages[0]?.page).toBe(2);
    expect(documents.documents[0]?.decision?.confirmed).toBe(true);
    const words = d.decode(d.wordsView, contract.words);
    expect(words.words).toEqual([{ id: 20, group: 'equipment_class', key: 'centrifugal-pump', label: 'Kreiselpumpe' }]);
    expect(words.language).toBe('de');
    expect(words.next).toBeNull();
    expect(words.version).toMatch(/^[0-9a-f]{64}$/u);
    const languages = d.decode(d.languagePacksView, contract.language_packs);
    expect(languages.packs[0]?.coverage[0]).toEqual({ group: 'equipment_class', total: 3, accepted: 0, proposed: 2 });
    const page = d.decode(d.languageTermsPage, contract.language_terms);
    expect(page.next).toBeNull();
    expect(page.revision).toMatch(/^[a-f0-9]{64}$/);
    expect(page.items[0]?.candidate_digests).toHaveLength(page.items[0]?.candidates.length ?? 0);
    expect(page.items[0]?.candidate_digests[0]).toMatch(/^[a-f0-9]{64}$/);
    expect(page.items[0]?.accepted).toBeNull();
    expect(page.items[0]?.candidates[0]?.synonyms).toContain('Zentrifugalpumpe');
    const term = d.decode(d.languageTermView, contract.language_term);
    expect(contract.language_term_query).toEqual({ operation: 'language_term', language: term.language, id: term.id });
    expect(term.wording?.provenance[0]?.source_id).toBe('Q627111');
    expect(term.wording?.base).toBe(false);
    const contracts = d.decode(d.outputContractsView, contract.output_contracts);
    expect(contracts.outputs.map((o) => o.fit.state)).toEqual(['loses', 'unknown', 'cant_take', 'takes_everything']);
    expect(contracts.outputs[0]?.contract?.cite).toBe('example-db@2');
    expect(contract.output_contracts_query).toEqual({ operation: 'output_contracts' });
    const sources = d.decode(d.sourceContractsView, contract.source_contracts);
    expect(sources.sources[0]?.language_sample).toEqual(contract.source_contracts.sources[0]?.language_sample);
    expect(sources.sources.map((s) => s.verdict.state)).toEqual(['some_wait', 'not_signed']);
    expect(sources.sources[0]?.rows.map((r) => [r.group, r.part, r.field, r.example, r.decided])).toEqual([['tree', 'machine', 'device', 'P-101', true], ['reading', 'unit', null, null, false]]);
    expect(sources.sources[0]?.broken[0]?.why).toMatch(/^contract broken:/);
    expect(contract.source_contracts_query).toEqual({ operation: 'source_contracts' });
    const arrived = d.decode(d.outputArrivedView, contract.output_arrived);
    expect([arrived.items.length, arrived.next, arrived.unavailable]).toEqual([1, '100', null]);
    expect(d.decode(d.outputArrivedView, contract.output_arrived_unavailable).unavailable).toMatch(/no history/);
    expect(contract.output_arrived_query).toEqual({ operation: 'output_arrived', output: 'example-db', after: '50' });
    expect(contracts.outputs[0]?.fields[1]?.guess).toMatch(/meaning/);
    expect(contracts.outputs[0]?.objects.map((o) => o.title)).toEqual(['Readings', 'Areas', 'Work orders']);
    expect(contracts.outputs[1]?.template).toBe('{site}/{area}/{machine}/{signal}');
    const preview = d.decode(d.outputPreviewView, contract.output_preview);
    expect(preview.items[0]?.pieces.map((p) => p.field)).toEqual([null, 'reading.value']);
    expect([preview.more, preview.fit.state]).toEqual([2, 'loses']);
    expect(d.decode(d.outputPreviewView, contract.output_preview_unavailable).unavailable).toMatch(/without sending/);
    expect(contract.output_preview_query).toEqual({ operation: 'output_preview', output: 'example-db', lines: [{ part: 'value', field: 'reading.value' }] });
    const came = d.decode(d.sourceCameInView, contract.source_came_in);
    expect(came.items[0]?.name.map((p) => p.field)).toEqual(['group', null, 'device']);
    expect([came.total, came.items[0]?.value]).toEqual([41, '1482']);
    expect(contract.source_came_in_query).toEqual({ operation: 'source_came_in', source: 'example-plc' });
    const learning = d.decode(d.learningView, contract.learning);
    expect(learning.packs.map((p) => p.kind)).toEqual(['normal-range', 'relation-curve', 'linear']);
    expect(learning.packs[1]?.curve?.bins[0]).toEqual([10, 22, 40]);
    expect(learning.packs[2]?.versions[1]?.decision?.by).toBe('engineer');
    expect(contract.learning_changes.map((c) => c.change.change)).toEqual(['train', 'approve', 'refuse', 'answer']);
    expect(contract.learning_query).toEqual({ operation: 'learning' });
    const tags = d.decode(d.tagPatternView, contract.tag_pattern);
    expect(tags.positions[1]?.typed).toBe(true);
    expect(tags.rows.items[0]?.place).toEqual(['Packing 2', 'Pump 101', 'speed']);
    expect(tags.pattern.positions[0]?.meanings).toEqual({ DUB: 'Dublin' });
    const checked = d.decode(d.syntaxView, contract.syntax);
    expect(checked.diagnostics.map((x) => x.severity)).toEqual(['error', 'warning', 'info']);
    expect(checked.diagnostics[0]?.fix).toBe('PT-101');
    const writes = d.decode(d.writesView, contract.writes);
    expect(writes.waiting[0]?.value).toBe(-5.5);
    expect(writes.last[0]?.outcome).toBe('manual_check');
  });
  it('sends requests in exactly the engine shapes', async () => {
    const fake = fakeEngine({
      'look:screens': ok(contract.screens),
      'look:sources': ok(contract.sources),
      'look:documents': ok(contract.documents),
      'look:document_file': ok(contract.document_file),
      'look:document_drawing': ok(contract.document_drawing),
      'look:machine_kind_proposals': ok(contract.machine_kind_proposals),
      'look:readings': ok(contract.readings),
      'look:plant': ok(contract.plant), 'look:machines': ok(contract.machines),
      'look:unsure': ok(contract.unsure), 'look:measures': ok(contract.measures),
      'look:unknown_words': ok(contract.unknown_words),
      'look:setup_draft': ok(contract.setup_drafts[0]),
      'look:viewer': ok(contract.viewer),
      'look:setup_choices': ok(contract.setup_choices),
      'look:schema_preview': ok(contract.schema_preview),
      'look:rules': ok(contract.rules),
      'look:rule': ok(contract.rule),
      'look:rule_moment': ok(contract.rule_moment),
      'look:relationships': ok(contract.relationships),
      'look:link_proposals': ok(contract.link_proposals),
      'look:link_draft': ok(contract.link_draft),
      '/v1/rules/review': ok(contract.review),
      '/v1/rules/apply': ok(contract.job),
      '/v1/context/review': ok(contract.review),
      '/v1/context/apply': ok(contract.job),
      '/v1/set-up/review': ok(contract.review),
      '/v1/set-up/apply': ok(contract.job),
    });
    const client = new Client('t', fake.fetcher);
    await client.screens();
    expect((await client.documents('high temperature alarm', 1)).model).toBe('hashed-ngram');
    const program = await client.documentFile('ab'.repeat(32), 'alarm', 50, 1);
    expect(program.findings[0]?.copies).toEqual(['alarmFQ1Bkp']);
    expect(program.machines[0]?.machine?.label).toBe('DRV-A1');
    expect([program.total, program.folded, program.next]).toEqual([5_012, 2_506, 50]);
    const drawn = await client.documentDrawing('ab'.repeat(32));
    expect(drawn.ties[0]?.points).toEqual([[96, 64], [240, 64]]);
    expect(drawn.nodes[0]?.kind).toBe('tank');
    const kinds = await client.machineKindProposals(1);
    expect(kinds.items[0]?.best?.kind).toBe('pump');
    expect(kinds.items[1]?.would_decide).toBe(contract.machine_kind_proposals.items[1]?.would_decide);
    await client.sources();
    await client.readings({ after: '10', limit: 1 });
    await client.plant('n1', { after: null, limit: 1 });
    await client.machines({ after: null, limit: 1 });
    await client.measures('n1', { after: null, limit: 1 });
    expect((await client.relationships('n1')).is_a).toEqual(['centrifugal pump', 'pump']);
    expect((await client.linkProposals()).items[0]?.word).toBe('feeds');
    expect((await client.linkDraft('P-101 feeds Tank 2')).to.label).toBe('Tank 2');
    await client.unsure({ after: null, limit: 1 });
    await client.unknownWords({ after: null, limit: 1 });
    await client.setupDraft();
    expect((await client.viewer()).roles).toEqual(['operator', 'viewer']);
    expect((await client.setupChoices()).schemas[0]?.levels).toEqual(['Enterprise', 'Site']);
    expect((await client.schemaPreview('isa95', ['Enterprise', 'Site'], 'Cork packaging')).sample.topic).toBe('Group/Site A');
    expect((await client.rules()).items).toHaveLength(3);
    expect((await client.rule('hot-tank')).versions[1]?.running).toBe(true);
    expect((await client.ruleMoment(1_000, 61_000)).readings[0]?.encoding).toBe('f32be');
    const edit = contract.edits[0];
    if (edit?.edit !== 'confirm' || edit.tag === undefined) {
      throw new Error('the first sample edit is a confirm');
    }
    const review = await client.review(contract.change.candidate.digest, { edit: 'confirm', tag: edit.tag });
    await client.apply(review);
    expect(fake.calls.slice(0, contract.queries.length).map((c) => c.body)).toEqual(contract.queries);
    expect(fake.calls[contract.queries.length]?.body).toEqual(contract.change);
    expect(fake.calls[contract.queries.length + 1]?.body).toEqual(contract.apply);
    const setup = contract.setup_change;
    const reviewed = await client.reviewSetup(setup.candidate.digest, { edit: 'site_name', name: setup.edit.name });
    await client.applySetup(reviewed);
    expect(fake.calls[contract.queries.length + 2]?.body).toEqual(setup);
    expect(fake.calls[contract.queries.length + 3]?.body).toEqual(contract.apply);
    const change = contract.rule_change;
    const ruled = await client.reviewRule(change.candidate.digest, change.candidate.id, { change: 'send', version: 2 });
    await client.applyRule(ruled);
    expect(fake.calls[contract.queries.length + 4]?.body).toEqual(change);
    expect(fake.calls[contract.queries.length + 5]?.body).toEqual(contract.apply);
    const decided = contract.document_change;
    await client.reviewDocument(decided.candidate.digest, 'ab'.repeat(32), true);
    expect(fake.calls[contract.queries.length + 6]?.body).toEqual(decided);
    const linked = contract.link_change;
    await client.reviewRelationship(linked.candidate.digest, { operation: 'propose_relationship', from: 'n1', relation: 'feeds', to: 'n5', why: 'the drawing shows the line' });
    expect(fake.calls[contract.queries.length + 7]?.body).toEqual(linked);
    const decision: RelationshipChange = { operation: 'decide_relationship', proposal: 'l1', approve: true };
    expect(decision).toEqual(contract.link_decision);
    const removal: RelationshipChange = { operation: 'remove_relationship', from: 'n1', relation: 'feeds', to: 'n5', why: 'the line was cut' };
    expect(removal).toEqual(contract.link_removal);
    const changes: RuleChange[] = [{ change: 'pause' }, { change: 'resume' }, { change: 'send', version: 2 }, { change: 'discard', version: 2 }, { change: 'restore', version: 1 }, { change: 'offer', sites: ['Dublin bottling'] }, { change: 'tests', version: 2, tests: d.decode(d.ruleView, contract.rule).tests.slice(0, 1).map((t) => t.case) }];
    expect(changes).toEqual(contract.rule_changes);
  });
  it('declines a proposed kind exactly as the engine reads it', async () => {
    const fake = fakeEngine({ '/v1/context/review': ok(contract.review) });
    const client = new Client('t', fake.fetcher);
    await client.reviewKindDecline(contract.kind_decline.candidate.digest, 'n1');
    expect(fake.calls[0]?.body).toEqual(contract.kind_decline);
    await client.reviewKindRule(contract.kind_rule_confirm.candidate.digest, 'TAC', true);
    expect(fake.calls[1]?.body).toEqual(contract.kind_rule_confirm);
    expect(d.decode(d.machineKindProposalsView, contract.machine_kind_proposals).rules[0]?.from).toEqual(['TAC1', 'TAC2']);
  });
  it('sends every mapping edit exactly as the engine reads it', async () => {
    const fake = fakeEngine({ '/v1/context/review': ok(contract.review) });
    const client = new Client('t', fake.fetcher);
    const tag = { device: 'press-1', address: 'D:100' };
    const edits: MappingEdit[] = [
      { edit: 'confirm', tag },
      { edit: 'correct', tag, cells: { equipment: 'Press 1' } },
      { edit: 'confirm_look_alikes', tag, evidence: 'drawing' },
      { edit: 'confirm', tag, evidence: 'requested-start', asked_at_ms: 4 },
      { edit: 'confirm_sure', machine: 'Press 1', evidence: 'drawing' },
      { edit: 'reject', tag, reason: 'not on this machine' },
      { edit: 'maintenance', machine: 'Press 1' },
      { edit: 'set_kind', machine: 'n1', kind: 'pump', evidence: 'drawing' },
      { edit: 'place', pattern: d.decode(d.namePattern, contract.tag_pattern.pattern), tags: [], count: 1198, digest: 'ab'.repeat(32), cells: {} },
      { edit: 'place', pattern: d.decode(d.namePattern, contract.tag_pattern.pattern), tags: [tag], count: 1, digest: 'ab'.repeat(32), cells: { area: 'Utilities' }, evidence: 'drawing' },
      { edit: 'unplace', tags: [tag] },
    ];
    for (const edit of edits) { await client.review('v', edit); }
    const sent = fake.calls.map((c) => c.body.edit);
    for (const sample of contract.edits) { expect(sent).toContainEqual(sample); }
  });
  it('sends the tag pattern and syntax queries exactly as the engine reads them', async () => {
    const fake = fakeEngine({ 'look:tag_pattern': ok(contract.tag_pattern), 'look:syntax_check': ok(contract.syntax) });
    const client = new Client('t', fake.fetcher);
    const q = contract.tag_pattern_query;
    await client.tagPattern({ pattern: d.decode(d.namePattern, q.pattern), show: 'misfit', search: q.search, after: q.after, limit: q.limit });
    await client.syntaxCheck(contract.syntax_query.text, 'rule', contract.syntax_query.cursor);
    expect(fake.calls.map((c) => c.body)).toEqual([q, contract.syntax_query]);
  });
  it('decodes the trend view and sends the trend query exactly as the engine reads it', async () => {
    const view = d.decode(d.trendView, contract.trend);
    expect(view.series[0]?.signal).toEqual({ source: 'press-1', address: 'D:100' });
    expect(view.series[0]?.buckets[0]).toEqual([1_800_000_000_000, -1.5, 41.25, 20.5, 40, 6]);
    expect(d.decode(d.readingsView, contract.readings).page.items[0]?.address).toBe('D:100');
    expect(() => d.decode(d.trendView, { series: [{ ...contract.trend.series[0], buckets: [[1, 2, 3]] }] })).toThrow(d.ShapeError);
    const fake = fakeEngine({ 'look:trend': ok(contract.trend) });
    const { signals, from_ms, to_ms, points } = contract.trend_query;
    await new Client('t', fake.fetcher).trend({ signals, from_ms, to_ms, points });
    expect(fake.calls[0]?.body).toEqual(contract.trend_query);
  });
  it('refuses a view that lost a field', () => {
    const broken: Record<string, unknown> = { ...contract.sources };
    delete broken.not_shown;
    expect(() => d.decode(d.sourcesView, broken)).toThrow(d.ShapeError);
  });
  it('checks the existing status wire fields consumed by flow and site counts', async () => {
    const status = { at_ms: 1, phase: 'running', sealed_values: 12, sealed_gaps: 2, faces: [{ name: 'archive', state: 'delivering', diagnostic: null, backlog_records: 3, puback_at_ms: 1 }] };
    const fake = fakeEngine({ 'look:status': ok(status) });
    expect(await new Client('t', fake.fetcher).status()).toEqual(status);
    expect(fake.calls[0]?.body).toEqual({ operation: 'status' });
    expect(() => d.decode(d.runtimeView, { ...status, faces: [{ name: 1 }] })).toThrow(d.ShapeError);
  });

});

describe('custom schemas in the engine contract', () => {
  it('decodes every schema shape and sends the engine own requests', async () => {
    expect(d.decode(d.schemasView, contract.schemas).items.map((s) => s.signals)).toEqual([41, null]);
    expect(d.decode(d.schemaNamesView, contract.schema).page.items[0]?.signal.address).toBe('D:100');
    expect(d.decode(d.signalNamesView, contract.signal_names).names[1]?.name).toBeNull();
    const fake = fakeEngine({
      'look:schemas': ok(contract.schemas),
      'look:schema': ok(contract.schema),
      'look:signal_names': ok(contract.signal_names),
      '/v1/schemas/review': ok(contract.review),
      '/v1/schemas/apply': ok(contract.job),
    });
    const client = new Client('t', fake.fetcher);
    await client.schemas();
    await client.schema('data-lake', { after: null, limit: 1 });
    await client.signalNames({ source: 'plc-1', address: 'D:100' });
    expect(fake.calls.map((c) => c.body)).toEqual(contract.schema_queries);
    const changes: SchemaChange[] = [{ change: 'put', text: 'id = "data-lake"\n' }, { change: 'remove' }];
    for (const [i, change] of changes.entries()) {
      const request = contract.schema_changes[i];
      const review = await client.reviewSchema(request?.candidate.digest ?? '', request?.candidate.id ?? '', change);
      await client.applySchema(review);
    }
    expect(fake.calls.slice(3).filter((c) => c.path === '/v1/schemas/review').map((c) => c.body)).toEqual(contract.schema_changes);
  });
});

describe('Packages that came with Kyubi in the engine contract', () => {
  it('decodes the cards, listed only (the installers install them)', async () => {
    const view = d.decode(d.packagesView, contract.packages);
    expect(view.bundled.map((b) => [b.id, b.group, b.suggested, b.installed])).toEqual([['native-mqtt-in', 'plant', true, false]]);
    const fake = fakeEngine({ 'look:packages': ok(contract.packages) });
    const client = new Client('t', fake.fetcher);
    await client.packages();
    expect(fake.calls[0]?.body).toEqual({ operation: 'packages' });
    expect(fake.calls.some((c) => c.path.startsWith('/v1/packages/'))).toBe(false);
  });
});

describe('Ask setup and uploads in the engine contract', () => {
  it('decodes the setup and an upload and sends the engine own requests, never a key it was not given', async () => {
    const setup = d.decode(d.askSetupView, contract.ask_setup);
    expect([setup.provider, setup.ready, setup.reason]).toEqual(['off', false, 'No Ask provider is set up']);
    expect(d.decode(d.uploadView, contract.upload).name).toBe('pumps.txt');
    expect(() => d.decode(d.askSetupView, { ...contract.ask_setup, provider: 'gpt' })).toThrow(d.ShapeError);
    const fake = fakeEngine({
      'look:ask_setup': ok(contract.ask_setup),
      '/v1/ask/setup/review': ok(contract.review),
      '/v1/ask/setup/apply': ok(contract.job),
      '/v1/uploads': ok(contract.upload),
    });
    const client = new Client('t', fake.fetcher);
    await client.askSetup();
    const review = await client.reviewAskSetup(setup.view, 'claude', null);
    await client.applyAskSetup(review);
    await client.upload('pumps.txt', 'text/plain', 'Pump 1 trips above 80 C.\n');
    expect(fake.calls[0]?.body).toEqual({ operation: 'ask_setup' });
    expect(fake.calls[1]?.body).toEqual(contract.ask_setup_change);
    expect(fake.calls[3]?.body).toEqual(contract.upload_request);
  });
});
