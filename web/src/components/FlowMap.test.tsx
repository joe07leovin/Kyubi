import { fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { FlowMap, type FlowNode } from './FlowMap';
import { FaultBanner } from './FaultBanner';
import { en } from '../strings/en';
import { expectAccessible } from '../test/a11y';

const node: FlowNode = { id: 'a', name: 'Press', subtitle: '2 tags', state: 'ok' };
describe('the shared flow map', () => {
  it('has an honest empty state and a selectable single node', async () => {
    const select = vi.fn();
    const view = render(<FlowMap columns={[]} links={[]} selected="" onSelect={select} />);
    expect(screen.getByText(en.r2.flowEmpty)).toBeTruthy();
    view.rerender(<FlowMap columns={[{ id: 'one', title: 'Sources', nodes: [node] }]} links={[]} selected="a" onSelect={select} />);
    const button = screen.getByRole('button', { pressed: true });
    button.focus(); await userEvent.keyboard('{Enter}');
    expect(select).toHaveBeenCalledWith('a');
    expectAccessible(view.container);
  });
  it('lays out fifty nodes from data and describes broken and testing links without colour', () => {
    const inputs = Array.from({ length: 49 }, (_, index) => ({ ...node, id: `n${String(index)}`, name: `Press ${String(index)}`, state: index === 0 ? 'stopped' : 'ok' } satisfies FlowNode));
    const links = inputs.map((input, index) => ({ id: input.id, from: input.id, to: node.id, state: index === 0 ? 'broken' : 'testing' } satisfies import('./FlowMap').FlowLink));
    const view = render(<FlowMap columns={[{ id: 'in', title: 'Sources', nodes: inputs }, { id: 'out', title: 'Edge', nodes: [node] }]} links={links} selected="" onSelect={() => undefined} />);
    expect(screen.getAllByRole('button')).toHaveLength(50);
    expect(view.container.querySelectorAll('.wire-broken > path')).toHaveLength(1);
    expect(view.container.querySelectorAll('.wire-testing path')).toHaveLength(48);
    expect(view.container.querySelector('.node-stopped')?.textContent).toContain(en.r2.flowStates.stopped);
    expect(within(screen.getByRole('list', { name: en.r2.links })).getAllByRole('listitem')).toHaveLength(49);
    expectAccessible(view.container);
  });
});
describe('the one fault banner', () => {
  it('is absent when clear, has one action and reveals additional faults in the same band', () => {
    const view = render(<FaultBanner state={{ kind: 'clear' }} now={4000} />);
    expect(screen.queryByRole('alert')).toBeNull();
    const fault = { id: 'a', name: 'Press', reason: 'Disconnected', since: 0, reaches: 'Local archive', action: { label: 'Open source', href: '#/sources' } };
    view.rerender(<FaultBanner state={{ kind: 'faults', faults: [fault, { ...fault, id: 'b', name: 'Meter' }] }} now={4000} />);
    expect(screen.getAllByRole('alert')).toHaveLength(1);
    expect(screen.getAllByRole('link')).toHaveLength(2);
    expect(screen.queryByText('Meter')).toBeNull();
    fireEvent.click(screen.getByRole('button'));
    expect(screen.getByText('Meter: Disconnected')).toBeTruthy();
    expectAccessible(view.container);
  });
});
