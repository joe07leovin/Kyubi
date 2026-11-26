// One mapping change asked on a page: a person confirms it in a dialog, then it is reviewed on the
// view it was made on, applied, and its outcome said once. Every naming part shares this.
import { MappingRefusal } from './ConfirmationEvidence';
import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef, useState } from 'react';
import { ConfirmDialog } from '../components/ConfirmDialog';
import type { NamingAsk } from '../components/NamingTable';
import { en } from '../strings/en';
import { useEngineChange, type Outcome, refusedText } from './change';
import { useEngine } from './engine';
import { queryKeys } from '../api/queryKeys';

const m = en.model;

export interface MappingChange {
  /** Ask the person to confirm `ask`, made on the mapping view `view`. */
  readonly ask: (ask: NamingAsk, view: string) => void;
  /** The dialog and the outcome line, placed where the part shows them. */
  readonly parts: React.ReactNode;
}

export function useMappingChange(done: () => void): MappingChange {
  const { client } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const [pending, setPending] = useState<{ readonly ask: NamingAsk; readonly view: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const said = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (outcome !== null) {
      said.current?.focus();
    }
  }, [outcome]);
  const confirm = () => {
    if (pending === null) {
      return;
    }
    setBusy(true);
    const { view, ask } = pending;
    void engineChange(() => client.review(view, ask.edit).then((review) => client.apply(review))).then(async (result) => {
      await cache.invalidateQueries({ queryKey: queryKeys.engine });
      setBusy(false);
      setPending(null);
      setOutcome(result);
      done();
    });
  };
  return {
    ask: (ask, view) => {
      setOutcome(null);
      setPending({ ask, view });
    },
    parts: <>
      <div ref={said} tabIndex={-1} className="said">
        {outcome === null ? null : outcome.kind === 'done' ? (
          <p role="status" aria-label={m.done}>{m.done}</p>
        ) : (
          <p role="alert" aria-label={outcome.kind === 'refused' ? refusedText(outcome) : en.unreachable.title}>{outcome.kind === 'refused' ? <MappingRefusal outcome={outcome} /> : en.unreachable.title}</p>
        )}
      </div>
      {pending === null ? null : (
        <ConfirmDialog
          title={pending.ask.title}
          body={pending.ask.body}
          confirmLabel={busy ? m.working : m.confirm}
          cancelLabel={m.cancel}
          busy={busy}
          onCancel={() => { setPending(null); }}
          onConfirm={confirm}
        />
      )}
    </>,
  };
}
