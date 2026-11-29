import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { en } from '../strings/en';
import { ViewTabs } from './ViewTabs';

describe('ViewTabs', () => {
  it('groups a tab count the way the body writes figures (1,244, never 1244)', () => {
    render(<ViewTabs label="Parts" tabs={[{ id: 'tags', label: 'Tags', count: 1244 }]} selected="tags" onSelect={() => undefined} />);
    expect(screen.getByRole('button', { name: `Tags${en.count(1244)}` }).textContent).toBe(`Tags${en.count(1244)}`);
    expect(en.count(1244)).not.toBe('1244');
  });
});
