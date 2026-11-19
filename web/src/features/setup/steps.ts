// The six set-up steps as data: their order, what each still needs, what a done step shows in
// the list, and whether a step needs the content's full width for its tables.
import type { SetupDraft } from '../../api/types';
import { en } from '../../strings/en';

const t = en.setup;
export const STEPS = ['name', 'schema', 'sources', 'tags', 'outputs', 'sign'] as const;
export type StepId = (typeof STEPS)[number];

/** Steps whose tables need the full content width; the rest are one centred block. */
const WIDE: readonly StepId[] = ['sources', 'tags'];
export const isWide = (step: StepId) => WIDE.includes(step);

/** What a step still needs before the next one; empty when it is done. */
export function missing(step: StepId, draft: SetupDraft): string {
  switch (step) {
    case 'name':
      return draft.site_name === null ? t.missing.name : '';
    case 'schema':
      return draft.schema === null ? t.missing.schema : '';
    default:
      return t.missing[step];
  }
}

/** What a done step shows in the list. */
export function chosen(step: StepId, draft: SetupDraft): string {
  switch (step) {
    case 'name':
      return draft.site_name ?? '';
    case 'schema':
      return draft.schema ?? '';
    default:
      return '';
  }
}

export function stepOf(value: string): StepId | null {
  return STEPS.find((s) => s === value) ?? null;
}

/** The first step still missing something: the furthest a person can go. */
export const firstOpen = (draft: SetupDraft): StepId => STEPS.find((s) => missing(s, draft) !== '') ?? 'sign';

/** The step shown: the one asked for in the address if it can be reached, else the first open. */
export function currentStep(asked: string, draft: SetupDraft): StepId {
  const wanted = stepOf(asked);
  const open = firstOpen(draft);
  return wanted !== null && STEPS.indexOf(wanted) <= STEPS.indexOf(open) ? wanted : open;
}
