import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { en } from '../strings/en';
import { expectAccessible } from '../test/a11y';
import { fakeEngine, ok, refuse, settings, type Handler } from '../test/fakeEngine';
import { readings, sources, unsure, tag } from '../test/samples';
import { App } from './App';

async function logIn(routes: Record<string, Handler>) {
  const fake = fakeEngine({ 'look:screens': ok(settings), ...routes });
  const view = render(<App fetcher={fake.fetcher} />);
  fireEvent.change(screen.getByLabelText(en.login.token), { target: { value: 'good-token' } });
  fireEvent.click(screen.getByRole('button', { name: en.login.submit }));
  await screen.findByRole('navigation', { name: en.nav.label });
  return { fake, ...view };
}

beforeEach(() => {
  window.sessionStorage.clear();
  window.location.hash = '#/';
});

describe('App', () => {
  it('asks for the login first and refuses a wrong token', async () => {
    const fake = fakeEngine({ 'look:screens': refuse(401, 'unauthorized') });
    const { container } = render(<App fetcher={fake.fetcher} />);
    expectAccessible(container);
    fireEvent.change(screen.getByLabelText(en.login.token), { target: { value: 'forged' } });
    fireEvent.click(screen.getByRole('button', { name: en.login.submit }));
    expect(await screen.findByRole('alert')).toHaveProperty('textContent', en.login.refused);
    expect(screen.queryByRole('navigation')).toBeNull();
  });

  it('shows Home with the sources reading and what needs a person', async () => {
    const { container } = await logIn({ 'look:sources': ok(sources), 'look:unsure': ok(unsure([tag('TT1')])) });
    expect(await screen.findByText(en.home.sourcesSummary(1, 2))).toBeTruthy();
    expect(await screen.findByText(en.home.unsure(1))).toBeTruthy();
    expectAccessible(container);
  });

  it('declares every rail entry from the registry; screens not built say so', async () => {
    await logIn({ 'look:sources': ok(sources), 'look:unsure': ok(unsure([])) });
    for (const word of [en.nav.home, en.nav.sources, en.nav.model, en.nav.rules]) {
      expect(screen.getByRole('link', { name: word })).toBeTruthy();
    }
    act(() => {
      window.location.hash = '#/rules';
      window.dispatchEvent(new HashChangeEvent('hashchange'));
    });
    expect(await screen.findByText(en.notInVersion.body)).toBeTruthy();
  });

  it('says Kyubi is not answering and stops showing values as live', async () => {
    let answering = true;
    const { fake } = await logIn({
      'look:sources': () => (answering ? { status: 200, body: sources } : 'unreachable'),
      'look:readings': () => (answering ? { status: 200, body: readings } : 'unreachable'),
    });
    act(() => {
      window.location.hash = '#/sources';
      window.dispatchEvent(new HashChangeEvent('hashchange'));
    });
    expect(await screen.findByText('Plant/Press 1/oil temperature')).toBeTruthy();
    answering = false;
    act(() => {
      window.location.hash = '#/';
      window.dispatchEvent(new HashChangeEvent('hashchange'));
    });
    act(() => {
      window.location.hash = '#/sources';
      window.dispatchEvent(new HashChangeEvent('hashchange'));
    });
    expect(await screen.findByRole('alert', { name: en.unreachable.title })).toBeTruthy();
    await waitFor(() => {
      expect(screen.queryByText('Plant/Press 1/oil temperature')).toBeNull();
    });
    expect(fake.calls.length).toBeGreaterThan(0);
  });
});
