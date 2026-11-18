import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { expectAccessible } from '../test/a11y';
import { Banner } from './Banner';
import { ConfirmDialog } from './ConfirmDialog';
import { EmptyState } from './EmptyState';
import { Nav } from './Nav';
import { Panel } from './Panel';
import { StatusBadge } from './StatusBadge';
import { Table } from './Table';
import { TreeNode, type TreeItem } from './TreeNode';

describe('Panel', () => {
  it('titles its content and stays accessible', () => {
    const { container } = render(
      <Panel title="Sources" sub="all of them">
        <p>inside</p>
      </Panel>,
    );
    expect(screen.getByRole('region', { name: 'Sources' })).toBeTruthy();
    expect(screen.getByText('inside')).toBeTruthy();
    expectAccessible(container);
  });
});

describe('EmptyState', () => {
  it('says what is missing in words', () => {
    render(<EmptyState text="Nothing is mapped yet." />);
    expect(screen.getByText('Nothing is mapped yet.')).toBeTruthy();
  });
});

describe('StatusBadge', () => {
  it('shows the word, not only a colour', () => {
    const { container } = render(<StatusBadge tone="fault" label="Stopped" />);
    expect(screen.getByText('Stopped')).toBeTruthy();
    expect(container.querySelector('.mark-fault')?.getAttribute('aria-hidden')).toBe('true');
  });
});

describe('Banner', () => {
  it('raises an alert for a fault and a status otherwise', () => {
    render(<Banner tone="fault" title="Not answering" />);
    expect(screen.getByRole('alert', { name: 'Not answering' })).toBeTruthy();
    render(<Banner tone="ok" title="Recorded" />);
    expect(screen.getByRole('status', { name: 'Recorded' })).toBeTruthy();
  });
});

describe('Table', () => {
  it('renders one row per item with each column, and marks faults', () => {
    const rows = [
      { id: 'a', v: 'one', bad: false },
      { id: 'b', v: 'two', bad: true },
    ];
    const { container } = render(
      <Table
        caption="Two rows"
        rows={rows}
        rowKey={(r) => r.id}
        isFault={(r) => r.bad}
        columns={[
          { key: 'id', header: 'Id', cell: (r) => r.id },
          { key: 'v', header: 'Value', cell: (r) => r.v },
        ]}
      />,
    );
    expect(screen.getAllByRole('row')).toHaveLength(3);
    expect(screen.getByRole('columnheader', { name: 'Value' })).toBeTruthy();
    expect(container.querySelectorAll('tr.is-fault')).toHaveLength(1);
    expectAccessible(container);
  });
});

describe('TreeNode', () => {
  const leaf: TreeItem = { id: 'leaf', label: 'Temperature', detail: null, children: 0 };
  const machine: TreeItem = { id: 'm', label: 'Press 1', detail: 'machine', children: 1 };
  const site: TreeItem = { id: 's', label: 'Plant', detail: 'site', children: 1 };
  const tree: Record<string, TreeItem[]> = { s: [machine], m: [leaf] };
  const Node = ({ item }: { item: TreeItem }) => (
    <TreeNode
      item={item}
      openLabel={(l) => `Open ${l}`}
      closeLabel={(l) => `Close ${l}`}
      open={(id) => (tree[id] ?? []).map((child) => <Node key={child.id} item={child} />)}
    />
  );
  it('uses the same part at every level and opens on request', () => {
    const { container } = render(
      <ul>
        <Node item={site} />
      </ul>,
    );
    expect(screen.queryByText('Press 1')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Open Plant' }));
    fireEvent.click(screen.getByRole('button', { name: 'Open Press 1' }));
    expect(screen.getByText('Temperature')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Close Plant' }).getAttribute('aria-expanded')).toBe('true');
    expectAccessible(container);
  });
});

describe('ConfirmDialog', () => {
  it('changes nothing until confirmed, and cancels on Escape', () => {
    const onConfirm = vi.fn();
    const onCancel = vi.fn();
    const { container } = render(
      <ConfirmDialog title="Confirm it?" body="Recorded." confirmLabel="Confirm" cancelLabel="Cancel" busy={false} onConfirm={onConfirm} onCancel={onCancel} />,
    );
    expect(screen.getByRole('dialog', { name: 'Confirm it?' })).toBeTruthy();
    expect(onConfirm).not.toHaveBeenCalled();
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(onCancel).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole('button', { name: 'Confirm' }));
    expect(onConfirm).toHaveBeenCalledTimes(1);
    expectAccessible(container);
  });
  it('cannot be pressed twice while busy', () => {
    render(<ConfirmDialog title="t" body="b" confirmLabel="Working" cancelLabel="Cancel" busy onConfirm={vi.fn()} onCancel={vi.fn()} />);
    expect(screen.getByRole('button', { name: 'Working' }).hasAttribute('disabled')).toBe(true);
  });
});

describe('Nav', () => {
  it('marks the current screen', () => {
    const icon = <svg aria-hidden="true" />;
    const { container } = render(
      <Nav
        label="Main"
        current="b"
        items={[
          { id: 'a', label: 'Home', href: '#/', icon },
          { id: 'b', label: 'Sources', href: '#/sources', icon },
        ]}
        end={[]}
      />,
    );
    expect(screen.getByRole('link', { name: 'Sources' }).getAttribute('aria-current')).toBe('page');
    expect(screen.getByRole('link', { name: 'Home' }).getAttribute('aria-current')).toBeNull();
    expectAccessible(container);
  });
});
