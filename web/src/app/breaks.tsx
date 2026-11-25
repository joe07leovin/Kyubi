// The review before a change says what it would break in the ontology: a person sees each rule
// and decides, before anything is applied. A change that breaks nothing goes on unasked.
import { useState } from 'react';
import type { Client } from '../api/client';
import type { JobHandle, Review, ViolationView } from '../api/types';
import { ConfirmDialog } from '../components/ConfirmDialog';
import { RuleBreaks } from '../components/RuleBreaks';
import { within } from '../lib/timers';
import { en } from '../strings/en';
import { operation, type Outcome } from './change';

const b = en.breaks;

export interface BreaksGate {
  /** Review with `review` (bounded), ask the person when it breaks a rule, then apply with
   * `engineChange`; null when the person went back, so nothing was applied. */
  readonly run: (review: () => Promise<Review>, engineChange: (submit: () => Promise<JobHandle>) => Promise<Outcome>) => Promise<Outcome | null>;
  /** The question, where the caller shows it. */
  readonly dialog: React.ReactNode;
}

export function useBreaksGate(client: Pick<Client, 'apply'>, waitMs: number): BreaksGate {
  const [asking, setAsking] = useState<{ readonly breaks: readonly ViolationView[]; readonly answer: (go: boolean) => void } | null>(null);
  const ask = (breaks: readonly ViolationView[]) => new Promise<boolean>((resolve) => {
    setAsking({ breaks, answer: (go) => { setAsking(null); resolve(go); } });
  });
  return {
    run: async (review, engineChange) => {
      const reviewed: { value: Review | null } = { value: null };
      const asked = await operation(async () => {
        reviewed.value = await within(waitMs, () => review());
        return { kind: 'done' };
      });
      const held = reviewed.value;
      if (asked.kind !== 'done' || held === null) { return asked; }
      if (held.breaks.length > 0 && !(await ask(held.breaks))) { return null; }
      return engineChange(() => client.apply(held));
    },
    dialog: asking === null ? null : (
      <ConfirmDialog title={b.gateTitle(asking.breaks.length)} body={b.gateBody} confirmLabel={b.gateApply} cancelLabel={b.gateBack} busy={false} onConfirm={() => { asking.answer(true); }} onCancel={() => { asking.answer(false); }}>
        <RuleBreaks items={asking.breaks} />
      </ConfirmDialog>
    ),
  };
}
