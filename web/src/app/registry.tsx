// Screens and the navigation as data. Adding a screen adds an entry here and its parts;
// nothing else switches on screen names.
import type { ComponentType, ReactNode } from 'react';
import { DecisionsScreen } from '../features/decisions/DecisionsScreen';
import { HomeScreen } from '../features/home/HomeScreen';
import { RulesScreen } from '../features/rules/RulesScreen';
import { ModelScreen } from '../features/model/ModelScreen';
import { SetupScreen } from '../features/setup/SetupScreen';
import { SettingsScreen } from '../features/settings/SettingsScreen';
import { SiteScreen } from '../features/site/SiteScreen';
import { LearningScreen } from '../features/learning/LearningScreen';
import { TeachScreen } from '../features/learning/TeachScreen';
import type { Strings } from '../strings/en';
import { Icon } from '../components/Icon';
import type { IconName } from '../components/Icon';

export type View = 'learning' | 'status' | 'sources' | 'readings' | 'machines' | 'measures' | 'unsure' | 'unknown_words' | 'setup_draft' | 'setup_choices' | 'rules' | 'rule';

export interface ScreenEntry {
  readonly id: keyof Strings['nav'];
  readonly route: string;
  /** Engine views the screen reads. */
  readonly views: readonly View[];
  /** None: shown in the rail, opens "not in this version". */
  readonly Screen: ComponentType | null;
  /** page: a long task with its own address, not in the rail. */
  readonly placement: 'top' | 'end' | 'page';
  /** The rail item marked while this screen is open; the screen's own `id` when unset. */
  readonly rail?: keyof Strings['nav'];
}

export const screens: readonly ScreenEntry[] = [
  { id: 'home', route: '#/', views: ['status', 'sources', 'unsure'], Screen: HomeScreen, placement: 'top' },
  { id: 'site', route: '#/site', views: ['status', 'sources', 'machines', 'readings'], Screen: SiteScreen, placement: 'top' },
  { id: 'model', route: '#/model', views: ['machines', 'measures', 'unsure', 'unknown_words'], Screen: ModelScreen, placement: 'top' },
  { id: 'rules', route: '#/rules', views: ['rules', 'rule'], Screen: RulesScreen, placement: 'top' },
  { id: 'decisions', route: '#/decisions', views: ['unsure', 'rules', 'learning'], Screen: DecisionsScreen, placement: 'top' },
  { id: 'learning', route: '#/learning', views: ['learning'], Screen: LearningScreen, placement: 'top' },
  { id: 'teach', route: '#/learning/teach', views: ['learning'], Screen: TeachScreen, placement: 'page', rail: 'learning' },
  { id: 'settings', route: '#/settings', views: [], Screen: SettingsScreen, placement: 'end' },
  { id: 'setup', route: '#/setup', views: ['setup_draft', 'setup_choices', 'sources'], Screen: SetupScreen, placement: 'page', rail: 'site' },
];

export function screenFor(hash: string): ScreenEntry {
  const path = hash.split('?')[0];
  const found = screens.find((s) => s.route === path) ?? screens.find((s) => s.route !== '#/' && hash.startsWith(`${s.route}/`)) ?? screens.find((s) => s.route === '#/');
  if (found === undefined) {
    throw new Error('the registry has no home screen');
  }
  return found;
}

const railIcons: Partial<Record<keyof Strings['nav'], IconName>> = { home: 'home', site: 'site', model: 'model', rules: 'rules', decisions: 'decisions', learning: 'learning', settings: 'settings' };
export function icon(entry: ScreenEntry): ReactNode {
  const name = railIcons[entry.id];
  return name === undefined ? null : <Icon name={name} size={20} />;
}
