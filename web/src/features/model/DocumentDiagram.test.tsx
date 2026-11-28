import { render, screen } from '@testing-library/react';
import { expect, it } from 'vitest';
import contract from '../../api/contract.json';
import { engineFor } from '../../test/fakeEngine';
import { en } from '../../strings/en';
import { DocumentDiagram } from './DocumentDiagram';

const t = en.documents.diagram;

it('draws each item with its name and each tie as a pipe, as the engine placed them', async () => {
  const { node } = engineFor({ 'look:document_drawing': { status: 200, body: contract.document_drawing } },
    <DocumentDiagram version={'ab'.repeat(32)} name="pumping.xml" />);
  const { container } = render(node);
  expect(await screen.findByRole('img', { name: t.label('pumping.xml') })).toBeTruthy();
  expect(screen.getByText('T-100')).toBeTruthy();
  expect(screen.getByText('P-101')).toBeTruthy();
  // No symbol in the sample: each item is drawn as a plain box; one pipe with its arrow.
  expect(container.querySelectorAll('rect')).toHaveLength(2);
  expect(container.querySelector('polyline')?.getAttribute('points')).toBe('96,64 240,64');
  expect(container.querySelectorAll('path')).toHaveLength(1);
});

it('draws nothing when the engine cannot draw the document', async () => {
  const { node, fake } = engineFor({ 'look:document_drawing': { status: 501, body: { error: 'unsupported', message: 'not here' } } },
    <DocumentDiagram version={'ab'.repeat(32)} name="pumping.xml" />);
  const { container } = render(node);
  await expect.poll(() => fake.calls.length).toBeGreaterThan(0);
  expect(container.querySelector('svg')).toBeNull();
});
