// What goes into one output (owner-approved docs/designs/site-out-map.md): a page of its own,
// Site › Out › output. The map reads from the target's side: one sentence per target field,
// grouped by the target's own objects, with the example value the output's own code renders.
// A pick changes the map locally (not signed); the verdict and "Will send" follow it, both from
// the engine (its fit and the output's delivering code); Sign applies every change at once as
// the contract's next version. Table names are renamed here too.
import { useEffect, useMemo, useState, type ReactNode } from 'react';
import type { ContractView, LineChange, MapField, OutputContractView, OutputPreviewView, PreviewLine } from '../../api/types';
import { useEngine, usePoll } from '../../app/engine';
import { refusedText, useEngineChange } from '../../app/change';
import { useUrlState } from '../../app/url';
import { within } from '../../lib/timers';
import { Button } from '../../components/Button';
import { InlinePicker, type PickerOption } from '../../components/InlinePicker';
import { MapGroup } from '../../components/MapGroup';
import { MapRow, type MapRowWords } from '../../components/MapRow';
import { PayloadPreview, type PayloadItem } from '../../components/PayloadPreview';
import { ScreenHeader } from '../../components/ScreenHeader';
import { Aperture } from '../../components/Aperture';
import { tone } from '../../components/State';
import { en } from '../../strings/en';

const m = en.map;
const words: MapRowWords = { needed: m.needed, yours: m.yours, eg: m.eg, guess: m.guess };

/** A field's last name in words: `Equipment.LastValueTime` reads "Last value time". */
export function fieldWords(name: string): string {
  const leaf = name.split(/[.:/]/u).pop() ?? name;
  const spaced = leaf.replace(/[{}]/gu, '').replace(/_/gu, ' ').replace(/([a-z0-9])([A-Z])/gu, '$1 $2').toLowerCase().trim();
  return spaced.charAt(0).toUpperCase() + spaced.slice(1);
}
/** The technical name beside the words, when it says something the words do not. */
export function techOf(name: string): string | null {
  const leaf = name.split(/[.:/]/u).pop() ?? name;
  return leaf.toLowerCase().replace(/[^a-z]/gu, '') === fieldWords(name).toLowerCase().replace(/[^a-z]/gu, '') ? null : leaf;
}
/** Whether a part of central type `from` fills a field of type `into` (as the engine checks). */
const fits = (from: string, into: string) => from === into || (from === 'integer' && into === 'number');
const nextCite = (cite: string) => {
  const at = cite.lastIndexOf('@');
  return `${cite.slice(0, at)}@${String(Number(cite.slice(at + 1)) + 1)}`;
};
const list = (parts: readonly string[]) => (parts.length <= 1 ? parts.join('') : `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1] ?? ''}`);

export function OutputMap({ output }: { readonly output: string }) {
  const [polled, reload] = usePoll((client, signal) => client.outputContracts(signal), 'output-contracts');
  const view = polled.kind === 'ready' ? polled.data.outputs.find((o) => o.output === output) ?? null : null;
  const site = <><a href="#/site?tab=out">{m.crumb.out}</a>{m.crumb.sep}<a href={`#/site?tab=out&selected=${encodeURIComponent(`output:${output}`)}`}>{output}</a></>;
  if (view === null) {
    return <ScreenHeader title={m.title(output)} breadcrumb={site} />;
  }
  const base = view.contract ?? view.proposal;
  return base === null
    ? <><ScreenHeader title={m.title(output)} breadcrumb={site} /><p className="caption">{en.contract.none}</p></>
    : <MapPage key={output} view={view} base={base} reload={reload} back={site} />;
}

function MapPage({ view, base, reload, back }: { readonly view: OutputContractView; readonly base: ContractView; readonly reload: () => void; readonly back: ReactNode }) {
  const { client, settings, now } = useEngine();
  const change = useEngineChange();
  const output = view.output;
  // Lines a person changed here, not signed yet: field -> part ('' sends nothing).
  const [changes, setChanges] = useState<Readonly<Record<string, string>>>({});
  const [selected, setSelected] = useUrlState('line');
  const [open, setOpen] = useState<string | null>(null);
  const [trying, setTrying] = useState<string | undefined>(undefined);
  const [pane, setPane] = useState<'send' | 'arrived'>('send');
  const [preview, setPreview] = useState<OutputPreviewView | null>(null);
  // The last answer for the map itself (no choice tried): where the choices' examples come from.
  const [settled, setSettled] = useState<{ readonly answer: OutputPreviewView; readonly parts: ReadonlyMap<string, string> } | null>(null);
  const [arrived, setArrived] = useState<{ readonly items: readonly PayloadItem[]; readonly said: string | null; readonly next: string | null } | null>(null);
  // What arrived, paged by the engine's cursor: the cursors of the pages walked so far (the
  // first page has none), so Newer goes back the way Older came.
  // A new contract starts again from the newest.
  const [walked, setWalked] = useState<{ readonly digest: string; readonly pages: readonly (string | null)[] }>({ digest: base.digest, pages: [null] });
  const pages = walked.digest === base.digest ? walked.pages : [null];
  const setPages = (next: readonly (string | null)[]) => { setWalked({ digest: base.digest, pages: next }); };
  const cursor = pages[pages.length - 1] ?? null;
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<string | null>(null);

  const signedLines = useMemo(() => new Map(base.lines.map((l) => [l.field, l])), [base]);
  const parts = (over: Readonly<Record<string, string>>): Map<string, string> => {
    const out = new Map(base.lines.map((l) => [l.field, l.part]));
    for (const [field, part] of Object.entries(over)) {
      if (part === '') { out.delete(field); } else { out.set(field, part); }
    }
    return out;
  };
  const lines = parts(changes);
  // While a choice is tried (hovered or arrowed onto), Will send shows what it would send.
  const shown = open !== null && trying !== undefined ? parts({ ...changes, [open]: trying }) : lines;
  // One question per distinct map: the lines as one sorted text, back to lines for the engine.
  const shownKey = [...shown].map(([field, part]) => `${field}\u0000${part}`).sort().join('\u0001');
  const asked = useMemo<readonly PreviewLine[]>(() => (shownKey === '' ? [] : shownKey.split('\u0001').map((entry) => {
    const [field = '', part = ''] = entry.split('\u0000');
    return { field, part };
  })), [shownKey]);
  const tried = open !== null && trying !== undefined;
  useEffect(() => {
    const controller = new AbortController();
    void client.outputPreview(output, asked, controller.signal)
      .then((answer) => { setPreview(answer); if (!tried) { setSettled({ answer, parts: new Map(asked.map((l) => [l.field, l.part])) }); } }, () => {
        if (!controller.signal.aborted) { setPreview({ output, fit: view.fit, items: [], more: 0, at_ms: null, unavailable: en.refused.unavailable }); }
      });
    return () => { controller.abort(); };
  }, [client, output, asked, tried, view.fit]);
  // What arrived is read when it is opened (it starts the output's package), never polled.
  useEffect(() => {
    if (pane !== 'arrived') { return; }
    const controller = new AbortController();
    void client.outputArrived(output, cursor, controller.signal).then(
      (v) => { setArrived({ items: v.items.map((i) => ({ place: i.place, pieces: [{ text: i.text, field: null }] })), said: v.unavailable, next: v.next }); },
      () => { if (!controller.signal.aborted) { setArrived({ items: [], said: en.refused.unavailable, next: null }); } },
    );
    return () => { controller.abort(); };
  }, [client, output, pane, base.digest, cursor]);

  // Examples come from what the output's code rendered for the map as it stands (never for a
  // choice only tried: a row's example always belongs to the part shown filling it), and for a
  // choice the value of any field filled from that part. None is ever made up.
  const valuesOf = (answer: OutputPreviewView | null) => {
    const out = new Map<string, string>();
    for (const piece of (answer?.items ?? []).flatMap((item) => item.pieces)) {
      if (piece.field !== null && piece.value !== null && !out.has(piece.field)) { out.set(piece.field, piece.value); }
    }
    return out;
  };
  const settledValue = valuesOf(settled?.answer ?? null);
  // A row's example, only when it was rendered with the part the row shows filling it now.
  const exampleOf = (field: string): string | null => (settled !== null && settled.parts.get(field) === lines.get(field) ? settledValue.get(field) ?? null : null);
  const partValue = (part: string): string | null => {
    for (const [field, p] of lines) { if (p === part && settledValue.has(field)) { return settledValue.get(field) ?? null; } }
    return null;
  };

  const changed = Object.keys(changes).filter((f) => (changes[f] ?? '') !== (signedLines.get(f)?.part ?? '')).length;
  const pending = Object.keys(changes).length > 0;
  const guessOf = (f: MapField) => (f.guess !== null && changes[f.name] === undefined && (signedLines.get(f.name)?.by ?? 'proposed') === 'proposed' ? f.guess : null);
  const guesses = view.fields.filter((f) => guessOf(f) !== null).length;
  const fit = pending || preview !== null ? (preview?.fit ?? view.fit) : view.fit;
  const proposalWaiting = !pending && view.contract !== null && view.proposal !== null;
  const cite = pending ? nextCite(view.contract?.cite ?? base.cite) : proposalWaiting ? view.proposal.cite : base.cite;
  const isSigned = !pending && !proposalWaiting && view.contract !== null;
  const canSign = view.contract !== null && (pending || proposalWaiting) && fit.state !== 'cant_take' && !busy;

  const sign = () => {
    const edit = pending
      ? { edit: 'contract_lines' as const, output, lines: Object.entries(changes).map(([field, part]): LineChange => ({ field, part: part === '' ? null : part })) }
      : { edit: 'contract_proposal' as const, output };
    submit(edit, () => { setChanges({}); setOpen(null); setPane('arrived'); setSaid(m.signedNow); });
  };
  const submit = (edit: Parameters<typeof client.reviewSetup>[1], done: () => void) => {
    if (busy) { return; }
    setBusy(true);
    setSaid(null);
    void within(settings.change_wait_ms, (signal) => client.setupDraft(signal))
      .then((draft) => change(() => client.reviewSetup(draft.view, edit).then((review) => client.applySetup(review))))
      .then((outcome) => {
        if (outcome.kind === 'done') { done(); } else { setSaid(outcome.kind === 'refused' ? refusedText(outcome) : en.refused.unavailable); }
        reload();
      }, () => { setSaid(en.refused.unavailable); })
      .finally(() => { setBusy(false); });
  };

  const focusRow = (field: string) => {
    document.querySelector<HTMLElement>(`.map-row[data-field="${CSS.escape(field)}"]`)?.focus();
  };
  const close = (field: string, giveFocus: boolean) => {
    setOpen(null);
    setTrying(undefined);
    if (giveFocus) { focusRow(field); }
  };
  const pick = (field: string, part: string) => {
    setChanges({ ...changes, [field]: part });
    setPane('send');
    close(field, true);
  };

  const row = (f: MapField) => {
    const part = lines.get(f.name) ?? null;
    const line = signedLines.get(f.name);
    const choices: PickerOption[] = [
      ...view.parts.filter((p) => fits(p.kind, f.kind)).map((p) => ({ id: p.name, label: m.part(p.name), example: partValue(p.name) })),
      ...(f.required ? [] : [{ id: '', label: m.none, apart: true }]),
    ];
    const guess = guessOf(f);
    return (
      <MapRow
        key={f.name}
        id={f.name}
        label={fieldWords(f.name)}
        tech={techOf(f.name)}
        fill={part === null ? null : m.part(part)}
        nothing={m.nothing}
        example={exampleOf(f.name)}
        needed={f.required}
        yours={changes[f.name] !== undefined && (changes[f.name] ?? '') !== (line?.part ?? '')}
        guess={guess === null ? null : `${guess}. ${m.confirm}`}
        selected={selected === f.name}
        open={open === f.name}
        words={words}
        onToggle={() => {
          setSelected(f.name, true);
          setPane('send');
          if (open === f.name) { close(f.name, true); } else { setTrying(undefined); setOpen(f.name); }
        }}
      >
        <InlinePicker
          label={m.pick(fieldWords(f.name))}
          heading={m.fits(fieldWords(f.name), m.kinds[f.kind] ?? f.kind)}
          options={choices}
          current={part ?? ''}
          onPick={(id) => { pick(f.name, id); }}
          onTry={setTrying}
          onClose={(giveFocus) => { close(f.name, giveFocus); }}
        />
      </MapRow>
    );
  };

  const grouped = view.objects.length === 0
    ? [{ key: '', title: view.schema ?? m.open, tech: null, each: null, note: null, fields: view.fields }]
    : view.objects.map((o) => ({ key: o.name, title: o.title, tech: o.name, each: o.each, note: o.note, fields: view.fields.filter((f) => f.object === o.name) }));
  const levels = view.template === null ? [] : [...view.template.matchAll(/\{([a-z_]+)\}/gu)].map((x) => x[1] ?? '');
  const lost = fit.state === 'loses' ? fit.parts.map(m.group) : [];
  const verdict = fit.state === 'takes_everything' ? { mark: m.marks.ok, tone: 'ok' as const, text: m.verdict.takes_everything }
    : fit.state === 'loses' ? { mark: m.marks.loss, tone: 'fault' as const, text: m.verdict.loses(list(lost)) }
    : fit.state === 'cant_take' ? { mark: m.marks.no, tone: 'fault' as const, text: m.verdict.cant_take(fit.why) }
    : { mark: m.marks.unknown, tone: 'none' as const, text: m.verdict.unknown };
  const highlight = open ?? (selected === '' ? null : selected);
  const sendItems: readonly PayloadItem[] = preview?.items ?? [];
  const source = pane === 'arrived'
    ? m.payload.arrivedFrom(view.contract?.cite ?? base.cite)
    : preview?.at_ms === null || preview?.at_ms === undefined ? '' : `${m.payload.from}, ${en.age.ago(now() - preview.at_ms)}${isSigned ? '' : m.payload.notSigned}`;

  return <>
    <ScreenHeader
      title={m.title(output)}
      sub={view.schema ?? undefined}
      breadcrumb={back}
      actions={<>
        <span className="map-cite">{m.contract} <span className="mono">{cite}</span>{m.dot(isSigned ? m.signed : m.notSigned)}</span>
        {view.contract === null ? <span className="caption">{m.signHere}</span>
          : <Button className="btn" data-primary busy={busy} disabled={!canSign} onClick={sign}>{m.sign}</Button>}
      </>}
    />
    <div className="map-verdict" role="status">
      <span className="map-verdict-main"><span className="map-mark" {...tone(verdict.tone)} aria-hidden="true">{verdict.mark}</span>{verdict.text}</span>
      {fit.state === 'loses' ? <span className="caption">{m.verdict.lossNote}</span> : null}
      {guesses === 0 ? null : <span className="map-guesses">{m.guesses(guesses)}</span>}
      <span className="map-by caption">{proposalWaiting ? m.proposal(view.proposal.cite) : m.proposed(view.schema, changed)}</span>
    </div>
    {view.paused === null ? null : <p className="map-paused" {...tone('fault')} role="alert">{view.paused}</p>}
    {said === null ? null : <p className="caption" role="status">{said}</p>}
    <div className="map-body">
      <div className="map-list">
        {levels.length === 0 ? null : (
          <MapGroup title={m.template} tech={view.template}>
            {levels.map((level) => <MapRow key={level} id={`{${level}}`} label={fieldWords(level)} tech={`{${level}}`} fill={m.part(level)} nothing={m.nothing} words={words} />)}
          </MapGroup>
        )}
        {grouped.map((g) => (
          <MapGroup key={g.key} title={g.title} tech={g.tech === g.title ? null : g.tech} feed={g.each === null ? null : m.each(g.each)} note={g.note}>
            {g.fields.map(row)}
          </MapGroup>
        ))}
        {(base.tables ?? []).length === 0 ? null : <Tables base={base} output={output} busy={busy} submit={submit} />}
        {lost.length === 0 ? null : <p className="map-notsent"><span className="map-mark" {...tone('fault')} aria-hidden="true">{m.marks.loss}</span><b>{m.notSent}</b> {list(lost)}</p>}
      </div>
      <PayloadPreview
        label={m.payload.label}
        tabs={{ label: m.payload.tabs, views: [{ id: 'send', label: m.payload.send }, { id: 'arrived', label: m.payload.arrived }] }}
        view={pane}
        onView={setPane}
        source={source}
        items={pane === 'send' ? sendItems : arrived?.items ?? []}
        highlight={pane === 'send' ? highlight : null}
        unavailable={pane === 'send' ? (preview === null ? m.payload.waiting : preview.unavailable) : arrived?.said ?? null}
        foot={pane === 'send' ? (preview === null || preview.items.length === 0 ? null : m.payload.foot(preview.items.length, preview.more)) : m.payload.arrivedFoot}
        pager={pane !== 'arrived' || arrived === null || (pages.length === 1 && arrived.next === null) ? null : {
          label: m.payload.pages,
          at: m.payload.page(pages.length, arrived.items.length),
          newer: m.payload.newer,
          older: m.payload.older,
          onNewer: pages.length === 1 ? null : () => { setPages(pages.slice(0, -1)); },
          onOlder: arrived.next === null ? null : () => { const next = arrived.next; setPages([...pages, next]); },
        }}
      />
    </div>
  </>;
}

/** The SQL tables' readable names, renamed in place: a row each, its rename field inline under
 * it; a suffix carries its reason (another output in the same database holds the plain name). */
function Tables({ base, output, busy, submit }: {
  readonly base: ContractView;
  readonly output: string;
  readonly busy: boolean;
  readonly submit: (edit: { readonly edit: 'contract_table'; readonly output: string; readonly table: string; readonly name: string }, done: () => void) => void;
}) {
  const [open, setOpen] = useState<string | null>(null);
  const [name, setName] = useState('');
  return (
    <MapGroup title={m.tables} tech={m.tablesTech}>
      {(base.tables ?? []).map((t) => (
        <MapRow
          key={t.role}
          id={`table:${t.role}`}
          label={fieldWords(t.role.replace('.', ' '))}
          tech={t.role}
          fill={t.name}
          nothing={m.nothing}
          note={t.why === null ? null : m.clash(t.why)}
          open={open === t.role}
          words={words}
          onToggle={() => { setName(t.name); setOpen(open === t.role ? null : t.role); }}
        >
          <Aperture className="picker">
            <form className="map-rename" onSubmit={(event) => { event.preventDefault(); submit({ edit: 'contract_table', output, table: t.role, name }, () => { setOpen(null); }); }}>
              <label htmlFor={`rename-${t.role}`} className="caption">{m.tableName(t.role)}</label>
              <input id={`rename-${t.role}`} className="input mono" value={name} onChange={(event) => { setName(event.target.value); }} onKeyDown={(event) => { if (event.key === 'Escape') { setOpen(null); } }} />
              <Button className="btn-2" busy={busy} disabled={name === t.name || name === ''} type="submit">{m.rename}</Button>
            </form>
          </Aperture>
        </MapRow>
      ))}
    </MapGroup>
  );
}
