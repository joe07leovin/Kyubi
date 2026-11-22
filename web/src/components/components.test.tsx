import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { en } from '../strings/en';
import { expectAccessible } from '../test/a11y';
import { Age, Freshness } from './Age';
import { Banner } from './Banner';
import { ConfirmDialog } from './ConfirmDialog';
import { EmptyState } from './EmptyState';
import { Nav } from './Nav';
import { Pager } from './Pager';
import { Panel } from './Panel';
import { Quantity } from './Quantity';
import { ScreenHeader } from './ScreenHeader';
import { StatusBadge } from './StatusBadge';
import { Table } from './Table';
import { TreeNode, type TreeItem } from './TreeNode';

const AT = 1_763_400_000_000;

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

describe('ScreenHeader', () => {
  it('takes the focus when the screen opens, so the next Tab goes into the screen', () => {
    render(<ScreenHeader title="Sources" sub="each connection" />);
    expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1, name: 'Sources' }));
  });
});

describe('EmptyState', () => {
  it('says what is missing in words', () => {
    render(<EmptyState text="Nothing is mapped yet." />);
    expect(screen.getByText('Nothing is mapped yet.')).toBeTruthy();
  });
});

describe('StatusBadge', () => {
  it('shows the word, not only a colour, with a different shape per meaning', () => {
    const { container } = render(
      <>
        <StatusBadge tone="fault" label="Stopped" />
        <StatusBadge tone="warn" label="Old" />
        <StatusBadge tone="ok" label="Reading" />
        <StatusBadge tone="none" label="Unknown" />
      </>,
    );
    for (const word of ['Stopped', 'Old', 'Reading', 'Unknown']) {
      expect(screen.getByText(word)).toBeTruthy();
    }
    for (const tone of ['fault', 'warn', 'ok', 'none']) {
      expect(container.querySelector(`.mark-${tone}`)?.getAttribute('aria-hidden')).toBe('true');
    }
  });
});

describe('Age and Freshness', () => {
  it('show the time and how old it is', () => {
    render(<Age at={AT} now={AT + 4_000} />);
    expect(screen.getByText(en.age.ago(4_000))).toBeTruthy();
    expect(screen.getByText(en.when(AT, AT + 4_000)).tagName).toBe('TIME');
  });
  it('mark a value old once it is past the stale time, and not before', () => {
    const { rerender } = render(<Freshness at={AT} now={AT + 4_000} staleAfter={15_000} />);
    expect(screen.queryByText(en.age.stale)).toBeNull();
    rerender(<Freshness at={AT} now={AT + 16_000} staleAfter={15_000} />);
    expect(screen.getByText(en.age.stale)).toBeTruthy();
    expect(screen.getByText(en.age.ago(16_000))).toBeTruthy();
  });
  it('count ages in the largest whole unit', () => {
    expect(en.age.ago(59_000)).toBe('59 s ago');
    expect(en.age.ago(3 * 60_000)).toBe('3 min ago');
    expect(en.age.ago(2 * 3_600_000)).toBe('2 h ago');
    expect(en.age.ago(400 * 86_400_000)).toBe('400 d ago');
  });
});

describe('Quantity', () => {
  it('shows a value with its unit, and says so when there is none', () => {
    const { rerender } = render(<Quantity value="41" unit="degC" />);
    expect(screen.getByText('41')).toBeTruthy();
    expect(screen.getByText('degC')).toBeTruthy();
    rerender(<Quantity value="20" unit={null} />);
    expect(screen.getByText(en.quantity.noUnit)).toBeTruthy();
    rerender(<Quantity value={null} unit={null} />);
    expect(screen.getByText(en.quantity.noValue)).toBeTruthy();
  });
});

describe('Nav', () => {
  it('shows no numeric badge on any rail icon; a count is quiet text after the label', () => {
    const icon = <svg data-testid="icon" />;
    const { container } = render(<Nav label="Places" current="home" end={[]} items={[
      { id: 'home', label: 'Home', href: '#/', icon, state: 'ready' },
      { id: 'decisions', label: 'Decisions', href: '#/decisions', icon, state: 'ready', countDescription: '12 waiting' },
    ]} />);
    expect(container.querySelector('.nav-count')).toBeNull();
    for (const link of container.querySelectorAll('.rail a, .rail .rail-later')) {
      // Nothing beside the icon but the label: every number lives inside the label text.
      for (const child of link.children) {
        if (child.classList.contains('rail-label') || child.classList.contains('sr-only')) continue;
        expect(child.textContent).not.toMatch(/\d/);
      }
    }
    // No number shown in the rail at all; the count is said to screen readers.
    for (const label of container.querySelectorAll('.rail-label')) expect(label.textContent).not.toMatch(/\d/u);
    expect(container.querySelector('#count-decisions')?.textContent).toBe('12 waiting');
  });

  it('marks a fault behind a screen with a red dot and says it to screen readers', () => {
    const icon = null;
    const { container } = render(<Nav label="Main" current="rules" end={[]} items={[
      { id: 'site', label: 'Site', href: '#/site', icon, state: 'ready', fault: 'A connection needs attention' },
      { id: 'rules', label: 'Rules', href: '#/rules', icon, state: 'ready' },
    ]} />);
    expect(container.querySelectorAll('.rail-dot')).toHaveLength(1);
    expect(container.querySelector('a[href="#/site"]')?.textContent).toContain('A connection needs attention');
  });
});

describe('Pager', () => {
  it('says which items are shown and moves by page', () => {
    const onNext = vi.fn();
    const { container, rerender } = render(<Pager what="tags" index={0} pageItems={100} shown={100} total={2000} onPrevious={null} onNext={onNext} />);
    expect(screen.getByText(en.pager.range(1, 100, 2000))).toBeTruthy();
    expect(screen.getByRole('button', { name: en.pager.previous }).hasAttribute('disabled')).toBe(true);
    fireEvent.click(screen.getByRole('button', { name: en.pager.next }));
    expect(onNext).toHaveBeenCalledTimes(1);
    expectAccessible(container);
    rerender(<Pager what="tags" index={19} pageItems={100} shown={100} total={2000} onPrevious={vi.fn()} onNext={null} />);
    expect(screen.getByText(en.pager.range(1901, 2000, 2000))).toBeTruthy();
    expect(screen.getByRole('button', { name: en.pager.next }).hasAttribute('disabled')).toBe(true);
  });
  it('shows no buttons when everything fits on one page', () => {
    render(<Pager what="tags" index={0} pageItems={100} shown={3} total={3} onPrevious={null} onNext={null} />);
    expect(screen.getByText(en.pager.range(1, 3, 3))).toBeTruthy();
    expect(screen.queryByRole('button')).toBeNull();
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
  it('renders one row per item with each column, washes lost and old rows, aligns numbers', () => {
    const rows = [
      { id: 'a', v: 'one', tone: 'none' as const },
      { id: 'b', v: 'two', tone: 'fault' as const },
      { id: 'c', v: 'three', tone: 'warn' as const },
    ];
    const { container } = render(
      <Table
        caption="Three rows"
        rows={rows}
        rowKey={(r) => r.id}
        rowTone={(r) => r.tone}
        columns={[
          { key: 'id', header: 'Id', cell: (r) => r.id },
          { key: 'v', header: 'Value', cell: (r) => r.v, align: 'end' },
        ]}
      />,
    );
    expect(screen.getAllByRole('row')).toHaveLength(4);
    expect(screen.getByRole('columnheader', { name: 'Value' }).className).toBe('end');
    expect(container.querySelectorAll('tr[data-tone="fault"]')).toHaveLength(1);
    expect(container.querySelectorAll('tr[data-tone="warn"]')).toHaveLength(1);
    expectAccessible(container);
  });
});

describe('TreeNode', () => {
  const leaf: TreeItem = { id: 'leaf', label: 'Temperature', detail: null, children: 0 };
  const machine: TreeItem = { id: 'm', label: 'Press 1', detail: 'machine', children: 1 };
  const site: TreeItem = { id: 's', label: 'Plant', detail: 'site', children: 1 };
  const tree: Record<string, TreeItem[]> = { s: [machine], m: [leaf] };
  function Node({ item }: { readonly item: TreeItem }) {
    return (
      <TreeNode
        item={item}
        openLabel={(l) => `Open ${l}`}
        closeLabel={(l) => `Close ${l}`}
        open={(id) => (tree[id] ?? []).map((child) => <Node key={child.id} item={child} />)}
      />
    );
  }
  it('uses the same part at every level and opens on request, by keyboard too', async () => {
    const user = userEvent.setup();
    const { container } = render(
      <ul>
        <Node item={site} />
      </ul>,
    );
    expect(screen.queryByText('Press 1')).toBeNull();
    await user.tab();
    await user.keyboard('{Enter}');
    await user.tab();
    await user.keyboard(' ');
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
    const dialog = screen.getByRole('dialog', { name: 'Confirm it?' });
    expect(dialog.getAttribute('aria-modal')).toBe('true');
    expect(onConfirm).not.toHaveBeenCalled();
    fireEvent.keyDown(dialog, { key: 'Escape' });
    expect(onCancel).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole('button', { name: 'Confirm' }));
    expect(onConfirm).toHaveBeenCalledTimes(1);
    expectAccessible(container);
  });
  it('cannot be pressed twice while busy', () => {
    render(<ConfirmDialog title="t" body="b" confirmLabel="Working" cancelLabel="Cancel" busy onConfirm={vi.fn()} onCancel={vi.fn()} />);
    expect(screen.getByRole('button', { name: 'Working' }).hasAttribute('disabled')).toBe(true);
  });
  it('keeps the keyboard inside while open and gives the focus back when closed', async () => {
    const user = userEvent.setup();
    function Asker() {
      const [open, setOpen] = useState(false);
      const close = () => {
        setOpen(false);
      };
      return (
        <>
          <button type="button" onClick={() => { setOpen(true); }}>
            Ask
          </button>
          <button type="button">Elsewhere</button>
          {open ? <ConfirmDialog title="Sure?" body="b" confirmLabel="Yes" cancelLabel="No" busy={false} onConfirm={close} onCancel={close} /> : null}
        </>
      );
    }
    render(<Asker />);
    const ask = screen.getByRole('button', { name: 'Ask' });
    await user.click(ask);
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Yes' }));
    await user.tab();
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'No' }));
    await user.tab();
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Yes' }));
    await user.tab({ shift: true });
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'No' }));
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(document.activeElement).toBe(ask);
  });
});

describe('Nav', () => {
  it('marks the current screen and the ones not in this version', () => {
    const icon = <svg aria-hidden="true" />;
    const { container } = render(
      <Nav
        label="Main"
        current="b"
        items={[
          { id: 'a', label: 'Home', href: '#/', icon, state: 'ready' },
          { id: 'b', label: 'Sources', href: '#/sources', icon, state: 'ready' },
          { id: 'c', label: 'Rules', href: '#/rules', icon, state: 'later', soon: 'soon' },
        ]}
        end={[]}
      />,
    );
    expect(screen.getByRole('link', { name: 'Sources' }).getAttribute('aria-current')).toBe('page');
    expect(screen.getByRole('link', { name: 'Home' }).getAttribute('aria-current')).toBeNull();
    expect(screen.queryByRole('link', { name: 'Rules' })).toBeNull();
    expect(screen.getByText('Rules').closest('.rail-later')?.getAttribute('aria-disabled')).toBe('true');
    expectAccessible(container);
  });
});
