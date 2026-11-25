// The naming table: one row per tag Kyubi could not name for sure, grouped by machine. The
// Model screen and the set-up Form's Tag names step mount this same part. It holds no engine
// state: the view comes in, each answer goes out as a question for the person to confirm.
import { useEffect, useId, useRef, useState } from 'react';
import type { EvidenceKind, MappingEdit, UnsureTag, UnsureView } from '../api/types';
import { en } from '../strings/en';
import { Select } from './Select';
import { Table } from './Table';

const m = en.model;
/** The engine's word for a proposal it is sure of. */
const SURE = 'High';

export interface NamingAsk {
  readonly edit: MappingEdit;
  readonly title: string;
  readonly body: string;
}

export interface NamingTableProps {
  readonly view: UnsureView;
  /** Whether other pages hold more tags than this one shows. */
  readonly morePages: boolean;
  /** The chosen evidence kind's id; empty when none is chosen. */
  readonly evidence: string;
  readonly onEvidence: (id: string) => void;
  /** Per machine, when a person said they were starting it. */
  readonly watching: Readonly<Record<string, number>>;
  readonly onWatch: (machine: string, on: boolean) => void;
  readonly onAsk: (ask: NamingAsk) => void;
  /** Whether this table owns the screen's one primary action. */
  readonly primary: boolean;
}

type Open = { readonly key: string; readonly mode: 'correct' | 'reject' } | null;

const keyOf = (tag: UnsureTag) => `${tag.tag.device}\u0000${tag.tag.address}`;
const confirmable = (tag: UnsureTag) => tag.problems.length === 0 && (tag.state === 'proposed' || tag.state === 'to_reconfirm');
const sure = (tag: UnsureTag) => tag.state === 'proposed' && tag.problems.length === 0 && tag.confidence === SURE;

/** Typing the right name for one tag, one field per mapping column; shared with DecisionTable. */
export function Correction({ tag, view, enabled, hint, onAsk, onCancel }: { readonly tag: UnsureTag; readonly view: UnsureView; readonly enabled: boolean; readonly hint: string; readonly onAsk: (cells: Record<string, string>) => void; readonly onCancel: () => void }) {
  const [cells, setCells] = useState<Record<string, string>>(() =>
    Object.fromEntries(view.columns.map((c) => [c.column, tag.guess.find((g) => g.column === c.header)?.value ?? ''])),
  );
  const form = useRef<HTMLFormElement>(null);
  useEffect(() => {
    form.current?.querySelector('input')?.focus();
  }, []);
  return (
    <form
      ref={form}
      className="correction"
      aria-label={m.correcting(tag.name)}
      onSubmit={(e) => {
        e.preventDefault();
        if (enabled) { onAsk(Object.fromEntries(Object.entries(cells).filter(([, v]) => v.trim() !== ''))); }
      }}
    >
      {view.columns.map((c) => {
        const id = `cell-${tag.tag.device}-${tag.tag.address}-${c.column}`;
        return (
          <div className="field" key={c.column}>
            <label htmlFor={id}>{c.header}</label>
            <input
              id={id}
              className="input"
              value={cells[c.column] ?? ''}
              onChange={(e) => {
                const value = e.target.value;
                setCells((now) => ({ ...now, [c.column]: value }));
              }}
            />
          </div>
        );
      })}
      <div className="acts">
        <button type="submit" className="btn-2" disabled={!enabled} aria-describedby={enabled ? undefined : hint}>
          {m.saveCorrection}
        </button>
        <button type="button" className="btn-2" onClick={onCancel}>
          {m.cancel}
        </button>
      </div>
    </form>
  );
}

function Rejection({ tag, onAsk, onCancel }: { readonly tag: UnsureTag; readonly onAsk: (reason: string) => void; readonly onCancel: () => void }) {
  const [reason, setReason] = useState('');
  const id = useId();
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => {
    field.current?.focus();
  }, []);
  return (
    <form
      className="correction"
      aria-label={m.rejecting(tag.name)}
      onSubmit={(e) => {
        e.preventDefault();
        if (reason.trim() !== '') { onAsk(reason.trim()); }
      }}
    >
      <div className="field">
        <label htmlFor={id}>{m.rejectReason}</label>
        <input ref={field} id={id} className="input" required value={reason} onChange={(e) => { setReason(e.target.value); }} />
      </div>
      <div className="acts">
        <button type="submit" className="btn-2" disabled={reason.trim() === ''}>{m.reject}</button>
        <button type="button" className="btn-2" onClick={onCancel}>{m.cancel}</button>
      </div>
    </form>
  );
}

export function NamingTable({ view, morePages, evidence, onEvidence, watching, onWatch, onAsk, primary }: NamingTableProps) {
  const [open, setOpen] = useState<Open>(null);
  const chooser = useId();
  const hint = useId();
  const kinds = view.evidence;
  const kind: EvidenceKind | null = kinds.find((k) => k.id === evidence) ?? null;
  const sent = kind === null ? {} : { evidence: kind.id };
  // A kind that needs a shift can only confirm one tag that was seen to move; the others
  // (several at once, a correction) need a kind that stands without one.
  const plain = kinds.length === 0 || (kind !== null && !kind.needs_shift);
  const moved = (tag: UnsureTag) => {
    const asked = watching[tag.machine];
    return asked !== undefined && tag.shifted_at_ms !== null && tag.shifted_at_ms >= asked;
  };
  const canConfirm = (tag: UnsureTag) => plain || (kind !== null && moved(tag));
  const rows = view.page.items;
  const firstSure = rows.find((tag) => tag.machine !== '' && sure(tag))?.machine;
  const firstRow = firstSure === undefined ? rows[0] : undefined;
  const toggle = (tag: UnsureTag, mode: 'correct' | 'reject') => {
    setOpen(open?.key === keyOf(tag) && open.mode === mode ? null : { key: keyOf(tag), mode });
  };
  const close = () => { setOpen(null); };

  return (
    <>
      {kinds.length === 0 ? null : (
        <div className="field naming-evidence">
          <label htmlFor={chooser}>{m.evidence}</label>
          <Select id={chooser} value={kind?.id ?? ''} onChange={(e) => { onEvidence(e.target.value); }}>
            <option value="">{m.evidenceNone}</option>
            {kinds.map((k) => <option key={k.id} value={k.id}>{k.label}</option>)}
          </Select>
          {kind === null ? <p id={hint} className="help">{m.evidenceNeeded}</p> : kind.needs_shift ? <p id={hint} className="help">{m.evidenceShift}</p> : null}
        </div>
      )}
      <Table
        caption={m.unsure}
        rows={rows}
        rowKey={keyOf}
        group={{
          of: (tag) => tag.machine,
          title: (machine, tags) => {
            const asked = watching[machine];
            return (
              <div className="stack">
                <span className="group-name">{machine === '' ? m.noMachine : machine}</span>
                <span className="help">{m.tagCount(tags.length)}</span>
                {asked === undefined ? null : <span className="help" role="status">{m.watching(machine, asked)}</span>}
              </div>
            );
          },
          actions: (machine, tags) => {
            const count = tags.filter(sure).length;
            const asked = watching[machine];
            const lead = primary && machine === firstSure;
            return (
              <div className="acts group-acts">
                {asked !== undefined ? (
                  <button type="button" className="btn-2" aria-label={m.stopWatchingOf(machine)} onClick={() => { onWatch(machine, false); }}>{m.stopWatching}</button>
                ) : kind?.needs_shift === true || tags.some((tag) => tag.ask !== '') ? (
                  <button type="button" className="btn-2" onClick={() => { onWatch(machine, true); }}>{m.starting(machine)}</button>
                ) : null}
                {machine === '' || count === 0 ? null : (
                  <button
                    type="button"
                    className={lead ? 'btn' : 'btn-2'}
                    data-primary={lead ? true : undefined}
                    disabled={!plain}
                    aria-describedby={plain ? undefined : hint}
                    onClick={() => { onAsk({ edit: { edit: 'confirm_sure', machine, ...sent }, title: m.sureAllTitle(machine), body: m.sureAllBody(count, morePages) }); }}
                  >
                    {m.confirmSure(machine)}
                  </button>
                )}
              </div>
            );
          },
        }}
        columns={[
          { key: 'tag', header: m.columns.tag, cell: (tag) => <span className="mono">{tag.name}</span> },
          { key: 'proposed', header: m.columns.proposed, cell: (tag) => tag.proposed !== '' ? tag.proposed : tag.state === 'unknown' || tag.guess.length === 0 ? m.noProposal : en.list(tag.guess.map((g) => en.cell(g.column, g.value))) },
          {
            key: 'why',
            header: m.columns.why,
            cell: (tag) => (
              <span className="stack why">
                <span>{tag.reason}</span>
                {tag.ask === '' ? null : <span>{tag.ask}</span>}
                {tag.questions.map((question) => <span key={question} className="help">{question}</span>)}
                {watching[tag.machine] === undefined ? null : <span className="help">{moved(tag) && tag.shifted_at_ms !== null ? m.movedAt(tag.shifted_at_ms) : m.notMoved}</span>}
              </span>
            ),
          },
          { key: 'confidence', header: m.columns.confidence, cell: (tag) => tag.state === 'proposed' ? tag.confidence : tag.state === 'unknown' ? m.unknownWhy[tag.unknown] ?? m.states.unknown : m.states[tag.state] },
          {
            key: 'action',
            header: m.columns.action,
            cell: (tag) => {
              const lead = primary && tag === firstRow;
              const first = confirmable(tag) ? 'confirm' : 'correct';
              const mode = open?.key === keyOf(tag) ? open.mode : null;
              return (
                <div className="acts row-acts">
                  {confirmable(tag) ? (
                    <button
                      type="button"
                      className={lead ? 'btn' : 'btn-2'}
                      data-primary={lead ? true : undefined}
                      disabled={!canConfirm(tag)}
                      aria-describedby={canConfirm(tag) ? undefined : hint}
                      onClick={() => {
                        const asked = watching[tag.machine];
                        onAsk({ edit: { edit: 'confirm', tag: tag.tag, ...sent, ...(kind?.needs_shift === true && asked !== undefined ? { asked_at_ms: asked } : {}) }, title: m.sureTitle(tag.name), body: m.sureBody });
                      }}
                    >
                      {m.confirm}
                    </button>
                  ) : null}
                  <button type="button" className={lead && first === 'correct' ? 'btn' : 'btn-2'} data-primary={lead && first === 'correct' ? true : undefined} aria-expanded={mode === 'correct'} onClick={() => { toggle(tag, 'correct'); }}>{m.correct}</button>
                  {tag.state === 'proposed' ? <button type="button" className="btn-2" aria-expanded={mode === 'reject'} onClick={() => { toggle(tag, 'reject'); }}>{m.reject}</button> : null}
                </div>
              );
            },
          },
        ]}
        details={(tag) => {
          if (open?.key !== keyOf(tag)) { return null; }
          if (open.mode === 'reject') {
            return <Rejection tag={tag} onCancel={close} onAsk={(reason) => { onAsk({ edit: { edit: 'reject', tag: tag.tag, reason }, title: m.rejectTitle(tag.name), body: m.rejectBody }); }} />;
          }
          return (
            <div className="row-detail">
              {tag.problems.length === 0 ? null : <p><span className="state-warn">{m.needs}</span>{en.r3.colon}<span>{en.list(tag.problems)}</span></p>}
              <Correction tag={tag} view={view} enabled={plain} hint={hint} onCancel={close} onAsk={(cells) => { onAsk({ edit: { edit: 'correct', tag: tag.tag, cells, ...sent }, title: m.sureTitle(tag.name), body: m.sureBody }); }} />
              {confirmable(tag) && tag.look_alikes > 0 ? (
                <div className="acts">
                  <span className="help">{m.alike(tag.look_alikes)}</span>
                  <button type="button" className="btn-2" disabled={!plain} aria-describedby={plain ? undefined : hint} onClick={() => { onAsk({ edit: { edit: 'confirm_look_alikes', tag: tag.tag, ...sent }, title: m.sureAlike(tag.name, tag.look_alikes), body: m.sureBody }); }}>{m.confirmAlike(tag.look_alikes)}</button>
                </div>
              ) : null}
            </div>
          );
        }}
      />
    </>
  );
}
