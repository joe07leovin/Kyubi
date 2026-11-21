import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import contract from '../../api/contract.json';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, refuse, settings, type Handler } from '../../test/fakeEngine';
import { Schemas } from './Schemas';

const t = en.schemas;
const reviewed = ok({ state: 'ready', value: { digest: 'd1', expires_at_ms: 1, approval_required: false } });
const applied = { '/v1/schemas/review': reviewed, '/v1/schemas/apply': ok({ id: 'change-1' }), '/v1/jobs/progress': ok({ state: 'complete', result: null }) };

function withEngine(routes: Record<string, Handler>) {
  return engineFor({ 'look:schemas': ok(contract.schemas), 'look:schema': ok(contract.schema), 'look:signal_names': ok(contract.signal_names), ...routes }, <Schemas />, {
    settings: { ...settings, refresh_ms: 60_000 },
  });
}

beforeEach(() => { window.location.hash = '#/model?tab=schemas'; });

describe('Schemas', () => {
  it('lists the schemas with what each names and who sends in it, and says when one cannot name every signal', async () => {
    const { node } = withEngine({});
    const { container } = render(node);
    expect(await screen.findByText('Data lake')).toBeTruthy();
    expect(screen.getByText(t.line(41, ['uns']))).toBeTruthy();
    expect(screen.getByText(t.line(null, []))).toBeTruthy();
    expectAccessible(container);
  });

  it('shows a schema names and the same signal in every schema', async () => {
    window.location.hash = '#/model?tab=schemas&schema=data-lake';
    render(withEngine({}).node);
    const name = await screen.findByRole('button', { name: 'plants.site_a.vsd_1.output_frequency' });
    fireEvent.click(name);
    expect(await screen.findByText(t.noName)).toBeTruthy();
  });

  it('saves an edited schema through review and apply, and says why a refused one was not kept', async () => {
    window.location.hash = '#/model?tab=schemas&schema=data-lake';
    const { node, fake } = withEngine(applied);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: t.save }));
    expect(await screen.findByText(t.saved)).toBeTruthy();
    expect(fake.calls.find((c) => c.path === '/v1/schemas/review')?.body).toEqual({ candidate: { id: 'data-lake', digest: contract.schemas.view }, change: { change: 'put', text: contract.schema.text } });
  });

  it('refuses with the engine reason', async () => {
    window.location.hash = '#/model?tab=schemas&schema=data-lake';
    render(withEngine({ '/v1/schemas/review': refuse(409, 'conflict') }).node);
    fireEvent.click(await screen.findByRole('button', { name: t.remove }));
    await waitFor(() => { expect(screen.getByText(en.refused.conflict)).toBeTruthy(); });
  });

  it('drafts a schema by asking and fills the editor with the checked text, saved only by the person', async () => {
    window.location.hash = '#/model?tab=schemas&schema=new';
    const ready = contract.schema_drafts[1];
    const { node, fake } = withEngine({ '/v1/schemas/ask/start': ok({ id: 'schema-draft-1' }), '/v1/schemas/ask/draft': ok(ready) });
    render(node);
    fireEvent.change(await screen.findByLabelText(t.ask), { target: { value: ready?.sentence } });
    fireEvent.click(screen.getByRole('button', { name: t.draft }));
    expect(await screen.findByText(t.drafted('claude-sonnet'))).toBeTruthy();
    expect(screen.getByRole('textbox', { name: t.edit })).toHaveProperty('value', ready?.text);
    expect(fake.calls.some((c) => c.path === '/v1/schemas/review')).toBe(false);
  });
});
