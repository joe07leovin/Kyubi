// What the learning engine learned, as the Learning, Teach and Decisions screens read it: one
// question (look `learning`) shared through the cache, a pack's state worked out once, and one
// way to change it (review on the view it was made on, then apply).
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import type { LearningChange, LearningPackView, LearningView, ModelVersionView } from '../api/types';
import { useEngineChange, type Outcome, refusedText } from './change';
import { useEngine, usePoll } from './engine';
import { en } from '../strings/en';
import { queryKeys } from '../api/queryKeys';

export type PackState = 'use' | 'waiting' | 'learning';

const labels: Readonly<Record<string, string | undefined>> = en.learning.kinds;

export function learningKindLabel(pack: LearningPackView): string {
  return labels[pack.kind] ?? pack.kind;
}

const MODELS: readonly LearningPackView['kind'][] = ['linear', 'logistic', 'tiny-net'];

/** A model is trained by a person and used only once approved; ranges and curves learn as readings arrive. */
export const isModel = (pack: LearningPackView) => MODELS.includes(pack.kind);

/** In use: an approved version (or a range or curve with readings); waiting: a version not yet decided. */
export function packState(pack: LearningPackView): PackState {
  if (!isModel(pack)) {
    return pack.samples > 0 && (pack.ranges.length > 0 || pack.curve !== null) ? 'use' : 'learning';
  }
  if (pack.versions.some((v) => v.decision === null)) {
    return 'waiting';
  }
  return pack.versions.some((v) => v.decision?.approved === true) ? 'use' : 'learning';
}

export interface Waiting {
  readonly pack: LearningPackView;
  readonly version: ModelVersionView;
}

/** Every version no person has decided on yet, newest pack order kept. */
export function waitingVersions(view: LearningView): readonly Waiting[] {
  return view.packs.flatMap((pack) => pack.versions.filter((v) => v.decision === null).map((version) => ({ pack, version })));
}

export function unansweredReadings(view: LearningView): number {
  return view.packs.reduce((total, p) => total + p.ranges.reduce((n, r) => n + (r.display?.outside.filter((s) => s.fault == null).length ?? 0), 0), 0);
}

export function useLearning() {
  return usePoll((client, signal) => client.learning(signal), 'learning');
}

export interface LearningDecide {
  readonly busy: boolean;
  readonly said: Outcome | null;
  readonly run: (view: string, resource: 'pack' | 'model', id: string, change: LearningChange) => void;
}

/** One learning change: reviewed on the view it was made on, applied, then every view reloads. */
export function useLearningChange(): LearningDecide {
  const { client } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Outcome | null>(null);
  return {
    busy,
    said,
    run: (view, resource, id, c) => {
      setBusy(true);
      setSaid(null);
      void engineChange(() => client.reviewLearning(view, resource, id, c).then((review) => client.applyLearning(review))).then(async (outcome) => {
        await cache.invalidateQueries({ queryKey: queryKeys.engine });
        setBusy(false);
        setSaid(outcome);
      });
    },
  };
}

/** What became of the last change, in one line under the head. */
export function Said({ decide, done }: { readonly decide: LearningDecide; readonly done: string }) {
  if (decide.said === null) {
    return null;
  }
  return <p className={decide.said.kind === 'done' ? 'state state-ok' : 'field-problem'} role="status">{decide.said.kind === 'done' ? done : decide.said.kind === 'refused' ? refusedText(decide.said) : en.unreachable.title}</p>;
}

