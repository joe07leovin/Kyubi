// The confirm step of a signed change: what the security key signs, in plain words and as the
// digest it signs, then one touch. Refused here, with the reason, where the browser cannot sign
// (an IP address, not https, another name); nothing is sent before the key answered.
import { useReducer, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import type { KeyAnswer, PolicyChange, Review, Signed, Signing, WriteChange } from '../api/types';
import { queryKeys } from '../api/queryKeys';
import { within } from '../lib/timers';
import { operation, useEngineChange, type Outcome } from './change';
import { Button } from '../components/Button';
import { DetailList } from '../components/DetailList';
import { en } from '../strings/en';
import { useEngine } from './engine';
import { here, isAnswer, next, placeRefusal, touchKey, type Ceremony, type Credentials, type KeyRefusal, type Place } from './securityKey';

const k = en.keys;

/** The refusal in words, naming the site to open where that is the way on. */
export function refusalText(why: KeyRefusal, site: string | null): string {
  const named = site ?? '';
  switch (why) {
    case 'ip': return k.refusals.ip(named);
    case 'insecure': return k.refusals.insecure(named);
    case 'other_name': return k.refusals.other_name(named);
    default: return k.refusals[why]();
  }
}

/** One change of a policy version, in words. */
export function changeText(c: PolicyChange): string {
  switch (c.change) {
    case 'add_key': return k.addKey(c.person, c.fingerprint);
    case 'remove_key': return k.removeKey(c.person, c.fingerprint);
    case 'roles': return k.roles(c.person, c.admin, c.requests, c.approves);
    case 'remove_person': return k.removePerson(c.person);
    case 'class': return k.setClass(c.name, c.points, c.approvers, c.weaker_tier);
    case 'remove_class': return k.removeClass(c.name);
    case 'setting': return k.setting(c.name, c.value);
  }
}

/** The facts of what is signed, as rows. */
export function signedRows(what: Signed, when: (at: number) => string): { readonly label: string; readonly value: string }[] {
  switch (what.kind) {
    // Every fact the digest is made from, so nothing signed goes unseen.
    case 'write': return [
      { label: k.action, value: k.write(what.action) },
      { label: k.point, value: what.point },
      { label: k.value, value: k.valueWith(what.value, what.unit) },
      // Marked text (escaped) or bytes (hex), never one read as the other.
      ...(what.parameters === null ? [] : [{ label: what.parameters.form === 'text' ? k.parameters : k.parametersHex, value: what.parameters.shown }]),
      { label: k.askedBy, value: what.by },
      { label: k.askedAt, value: when(what.issued_at_ms) },
      { label: k.validUntil, value: when(what.expires_at_ms) },
      { label: k.command, value: what.id },
      { label: k.encoding, value: what.encoding },
      { label: k.gatewayPolicy, value: what.gateway_policy },
      { label: k.approvalPolicy, value: what.approval_policy },
    ];
    case 'key': return [{ label: k.action, value: k.key(what.person) }];
    case 'policy': return [
      { label: k.action, value: k.policy(what.version) },
      ...what.changes.map((c, i) => ({ label: String(i + 1), value: changeText(c) })),
    ];
    case 'clear_kill': return [{ label: k.action, value: k.clearKill }];
    case 'acknowledge_recovery': return [{ label: k.action, value: k.acknowledge(what.fingerprint) }];
    case 'release': return [
      { label: k.action, value: k.release(what.point) },
      { label: k.kyubiValue, value: what.kyubi === null ? k.notWritten : k.valueWith(what.kyubi, what.unit) },
      { label: k.otherValue, value: k.valueWith(what.other, what.unit) },
      { label: k.seenAt, value: when(what.seen_at_ms) },
    ];
    case 'commission': return [{ label: k.action, value: k.commission(what.point) }];
  }
}

export interface SignStepProps {
  readonly signing: Signing;
  /** Hand the key's answer on; resolves once the change is handed over (or refused). */
  readonly onAnswer: (answer: KeyAnswer) => Promise<void>;
  readonly onCancel: () => void;
  /** Where the page is open (the browser's, unless a test says otherwise). */
  readonly place?: Place;
  /** The browser's credentials (a test's otherwise). */
  readonly credentials?: Credentials;
}

/** Show exactly what is signed, then ask the key for one signature. */
export function SignStep({ signing, onAnswer, onCancel, place, credentials }: SignStepProps) {
  const { settings, now } = useEngine();
  const [state, dispatch] = useReducer(next, { step: 'confirm', signing } satisfies Ceremony);
  const where = place ?? here();
  const blocked = placeRefusal(where, signing.site);
  const why = blocked ?? (state.step === 'refused' ? state.why : null);
  const sign = () => {
    dispatch({ kind: 'sign' });
    void touchKey(credentials ?? navigator.credentials, signing, settings.change_wait_ms, where).then(async (answer) => {
      if (!isAnswer(answer)) { dispatch({ kind: 'refused', why: answer }); return; }
      dispatch({ kind: 'answered' });
      await onAnswer(answer);
      dispatch({ kind: 'done' });
    });
  };
  return <section className="panel sign-step" aria-labelledby="sign-step-title">
    <div className="panel-head"><h3 id="sign-step-title" className="h3">{k.signs}</h3></div>
    <div className="panel-body">
      <DetailList rows={[...signedRows(signing.what, (at) => en.when(at, now())), { label: k.digest, value: <span className="mono">{signing.digest}</span> }]} />
      <p className="help">{k.honest}</p>
      {why === null ? null : <p className="field-problem" role="alert">{refusalText(why, signing.site)}</p>}
      {state.step === 'touch' ? <p role="status">{k.touch}</p> : state.step === 'sending' ? <p role="status">{k.sending}</p> : null}
      <div className="acts">
        <button type="button" className="btn-2" disabled={state.step === 'touch' || state.step === 'sending'} onClick={onCancel}>{k.cancel}</button>
        <Button type="button" className="btn" data-primary disabled={blocked !== null} busy={state.step === 'touch' || state.step === 'sending'} onClick={sign}>{k.sign}</Button>
      </div>
    </div>
  </section>;
}

/** A reviewed change waiting for the person's key. */
export interface ToSign { readonly review: Review & { readonly command_id: string | null }; readonly signing: Signing }

/** One signed write change: review, show what is signed, apply with the key's answer. */
export function useSignedChange(ended?: (outcome: Outcome) => void) {
  const { client, settings } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Outcome | null>(null);
  const [toSign, setToSign] = useState<ToSign | null>(null);
  return {
    busy, said, toSign,
    /** Review `change` on `digest` (the gateway policy, the approval policy or the waiting change). */
    start: (digest: string, id: string, change: WriteChange, reviewed?: (review: ToSign['review']) => void) => {
      if (busy) { return; }
      setBusy(true);
      setSaid(null);
      let held = false;
      void operation(async () => {
        const review = await within(settings.change_wait_ms, (signal) => client.reviewWrite(digest, id, change, signal));
        reviewed?.(review);
        if (review.signing === null) {
          return engineChange(() => within(settings.change_wait_ms, (signal) => client.applyWrite(review, null, signal)));
        }
        setToSign({ review, signing: review.signing });
        held = true;
        return { kind: 'done' };
      }).then(async (outcome) => {
        setBusy(false);
        if (!held) { setSaid(outcome); ended?.(outcome); await cache.invalidateQueries({ queryKey: queryKeys.engine }); }
      });
    },
    /** The key's answer: applied, then the views read again. */
    answer: async (answer: KeyAnswer) => {
      if (toSign === null) { return; }
      const outcome = await engineChange(() => within(settings.change_wait_ms, (signal) => client.applyWrite(toSign.review, answer, signal)));
      setToSign(null);
      setSaid(outcome);
      ended?.(outcome);
      await cache.invalidateQueries({ queryKey: queryKeys.engine });
    },
    cancel: () => { setToSign(null); },
  };
}
