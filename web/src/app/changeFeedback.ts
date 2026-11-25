import type { Outcome } from './change';
import type { ErrorCode } from '../api/types';
import { en } from '../strings/en';

const refusal = (code: ErrorCode): string => en.refused[code];

/** Only a pre-acceptance refusal may use wording that promises no change. */
export function changeProblem(outcome: Exclude<Outcome, { kind: 'done' }>, describeRefusal: (code: ErrorCode) => string = refusal): string {
  if (outcome.kind === 'unconfirmed') { return en.changeUnconfirmed; }
  if (outcome.kind === 'unreachable') { return en.unreachable.title; }
  return describeRefusal(outcome.code);
}
