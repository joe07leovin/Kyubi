// Screens and the navigation as data. Adding a screen adds an entry here and its parts;
// nothing else switches on screen names.
import type { ComponentType, ReactNode } from 'react';
import { HomeScreen } from '../features/home/HomeScreen';
import { ModelScreen } from '../features/model/ModelScreen';
import { SourcesScreen } from '../features/sources/SourcesScreen';
import type { Strings } from '../strings/en';
import { icons } from './icons';

export type View = 'status' | 'sources' | 'readings' | 'machines' | 'measures' | 'unsure' | 'unknown_words';

export interface ScreenEntry {
  readonly id: keyof Strings['nav'] & keyof typeof icons;
  readonly route: string;
  /** Engine views the screen reads. */
  readonly views: readonly View[];
  /** None: shown in the rail, opens "not in this version". */
  readonly Screen: ComponentType | null;
  readonly placement: 'top' | 'end';
}

export const screens: readonly ScreenEntry[] = [
  { id: 'home', route: '#/', views: ['status', 'sources', 'unsure'], Screen: HomeScreen, placement: 'top' },
  { id: 'sources', route: '#/sources', views: ['status', 'sources', 'readings'], Screen: SourcesScreen, placement: 'top' },
  { id: 'approvals', route: '#/approvals', views: [], Screen: null, placement: 'top' },
  { id: 'rules', route: '#/rules', views: [], Screen: null, placement: 'top' },
  { id: 'model', route: '#/model', views: ['machines', 'measures', 'unsure', 'unknown_words'], Screen: ModelScreen, placement: 'top' },
  { id: 'outputs', route: '#/outputs', views: [], Screen: null, placement: 'top' },
  { id: 'settings', route: '#/settings', views: [], Screen: null, placement: 'end' },
];

export function screenFor(hash: string): ScreenEntry {
  const found = screens.find((s) => s.route === hash.split('?')[0] || (s.route !== '#/' && hash.startsWith(`${s.route}/`))) ?? screens.find((s) => s.route === '#/');
  if (found === undefined) {
    throw new Error('the registry has no home screen');
  }
  return found;
}

export function icon(entry: ScreenEntry): ReactNode {
  return icons[entry.id];
}
