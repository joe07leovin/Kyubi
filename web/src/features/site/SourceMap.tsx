// What comes from one source (the output map's design, read the other way): a page of its own,
// Site › In › source. One sentence per central part the source fills, grouped by the central
// objects: the source's field on the left, Kyubi's part on the right, the example the engine
// read. The same parts as the output map (MapGroup, MapRow, InlinePicker, PayloadPreview); the
// verdict and the tags that wait come from the engine's source_contracts look.
import { useEffect, useState, type ReactNode } from 'react';
import type { SourceCameInView, SourceContractView, SourceMapRow } from '../../api/types';
import { useEngine, usePoll } from '../../app/engine';
import { refusedText, useEngineChange } from '../../app/change';
import { within } from '../../lib/timers';
import { Button } from '../../components/Button';
import { InlinePicker, type PickerOption } from '../../components/InlinePicker';
import { MapGroup } from '../../components/MapGroup';
import { MapRow, type MapRowWords } from '../../components/MapRow';
import { PayloadPreview, type PayloadItem } from '../../components/PayloadPreview';
import { ScreenHeader } from '../../components/ScreenHeader';
import { tone } from '../../components/State';
import { en } from '../../strings/en';
import { fieldWords, techOf } from './OutputMap';

const m = en.map;
const sm = en.map.source;
const words: MapRowWords = { needed: m.needed, yours: m.yours, eg: m.eg, guess: m.guess };
const fits = (from: string, into: string) => from === into || (from === 'integer' && into === 'number');
/** A picker choice that moves the row's part to another field (ids of parts never hold it). */
const MOVE = 'move:';

export function SourceMap({ source }: { readonly source: string }) {
  const [polled, reload] = usePoll((client, signal) => client.sourceContracts(signal), 'source-contracts');
  const view = polled.kind === 'ready' ? polled.data.sources.find((s) => s.source === source) ?? null : null;
  const crumb = <><a href="#/site?tab=in">{m.crumb.in}</a>{m.crumb.sep}<a href={`#/site?tab=in&selected=${encodeURIComponent(`source:${source}`)}`}>{source}</a></>;
  return view === null
    ? <ScreenHeader title={m.sourceTitle(source)} breadcrumb={crumb} />
    : <SourcePage key={view.source} view={view} reload={reload} crumb={crumb} />;
}

function SourcePage({ view, reload, crumb }: { readonly view: SourceContractView; readonly reload: () => void; readonly crumb: ReactNode }) {
  const { client, settings, now } = useEngine();
  const change = useEngineChange();
  const [open, setOpen] = useState<string | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<string | null>(null);
  const [pane, setPane] = useState<'came' | 'waiting'>('came');
  const [came, setCame] = useState<SourceCameInView | null>(null);
  const signed = view.contract !== null;
  const shown = view.contract ?? view.proposal;
  const kindOf = (field: string) => view.fields.find((f) => f.name === field)?.kind ?? 'text';
  const partKind = (part: string) => view.parts.find((p) => p.name === part)?.kind ?? 'text';
  const fed = new Set(view.rows.flatMap((r) => (r.field === null ? [] : [r.field])));
  // What came in is read when it is shown and again when the contract changes (its pieces are
  // read by the contract), never polled.
  const cite = (view.contract ?? view.proposal)?.cite ?? '';
  useEffect(() => {
    if (pane !== 'came') { return; }
    const controller = new AbortController();
    void client.sourceCameIn(view.source, controller.signal).then(setCame, () => {
      if (!controller.signal.aborted) { setCame({ source: view.source, items: [], total: 0, unavailable: en.refused.unavailable }); }
    });
    return () => { controller.abort(); };
  }, [client, view.source, pane, cite]);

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
  const keyOf = (r: SourceMapRow) => `${r.group}:${r.part}`;
  const focusRow = (key: string) => { document.querySelector<HTMLElement>(`.map-row[data-field="${CSS.escape(key)}"]`)?.focus(); };
  const close = (key: string, giveFocus: boolean) => { setOpen(null); if (giveFocus) { focusRow(key); } };
  const pick = (r: SourceMapRow, id: string) => {
    const key = keyOf(r);
    close(key, true);
    // A fed row changes the part its field fills (or unmaps it), or moves its part to another
    // field: one change, both lines (the old field unmapped), one version. An empty row takes
    // a field.
    const moveTo = id.startsWith(MOVE) ? id.slice(MOVE.length) : null;
    const edit = r.field === null
      ? (id === '' ? null : { edit: 'source_contract_line' as const, source: view.source, field: id, part: r.part })
      : moveTo !== null
        ? { edit: 'source_contract_lines' as const, source: view.source, lines: [{ field: moveTo, part: r.part }, { field: r.field, part: null }] }
        : { edit: 'source_contract_line' as const, source: view.source, field: r.field, part: id === '' ? null : id };
    if (edit !== null) { submit(edit, () => { setSaid(m.signedNow); }); }
  };

  const row = (r: SourceMapRow) => {
    const key = keyOf(r);
    const options: PickerOption[] = r.field === null
      ? view.fields.filter((f) => !fed.has(f.name) && fits(f.kind, partKind(r.part))).map((f) => ({ id: f.name, label: fieldWords(f.name), example: null }))
      : [
          ...view.parts.filter((p) => fits(kindOf(r.field ?? ''), p.kind)).map((p) => ({ id: p.name, label: m.part(p.name), example: null })),
          ...view.fields.filter((f) => f.name !== r.field && fits(f.kind, partKind(r.part))).map((f, index) => ({ id: `${MOVE}${f.name}`, label: sm.moveTo(fieldWords(f.name)), example: null, apart: index === 0 })),
          { id: '', label: sm.none, apart: true },
        ];
    const guess = r.field !== null && !r.decided ? `${sm.guess}. ${m.confirm}` : null;
    return (
      <MapRow
        key={key}
        id={key}
        label={r.field === null ? m.nothing : fieldWords(r.field)}
        tech={r.field === null ? null : techOf(r.field)}
        fill={m.part(r.part)}
        nothing={m.nothing}
        example={r.example}
        guess={guess}
        note={r.names > 1 ? sm.names(r.names) : null}
        selected={selected === key}
        open={open === key}
        arrow="out"
        words={words}
        onToggle={signed && options.length > 0 ? () => { setSelected(key); setOpen(open === key ? null : key); } : undefined}
      >
        <InlinePicker
          label={sm.pick(m.part(r.part))}
          heading={r.field === null ? sm.fills(m.part(r.part)) : sm.goes(fieldWords(r.field))}
          options={options}
          current={r.field === null ? '' : r.part}
          onPick={(id) => { pick(r, id); }}
          onTry={() => undefined}
          onClose={(giveFocus) => { close(key, giveFocus); }}
        />
      </MapRow>
    );
  };

  const groups = [...new Set(view.rows.map((r) => r.group))];
  const v = view.verdict;
  const verdict = v.state === 'places_everything' ? { mark: m.marks.ok, tone: 'ok' as const, text: sm.verdict.places_everything }
    : v.state === 'some_wait' ? { mark: m.marks.loss, tone: 'fault' as const, text: sm.verdict.some_wait(v.waiting) }
    : { mark: m.marks.unknown, tone: 'none' as const, text: sm.verdict.not_signed };
  const undecided = view.rows.filter((r) => r.field !== null && !r.decided).length;
  // The part of each received name the selected (or open) line reads is marked.
  const focused = view.rows.find((r) => keyOf(r) === (open ?? selected));
  const highlight = focused?.field ?? null;
  const cameItems: readonly PayloadItem[] = (came?.items ?? []).map((r) => ({
    place: '',
    pieces: [
      ...r.name.map((p) => ({ text: p.text, field: p.field })),
      { text: ` = ${r.value ?? '-'}${r.unit === null ? '' : ` ${r.unit}`}\n${[r.quality, r.at_ms === null ? null : en.age.ago(now() - r.at_ms)].filter((x) => x !== null).join(' \u00b7 ')}`, field: null },
    ],
  }));
  return <>
    <ScreenHeader
      title={m.sourceTitle(view.source)}
      breadcrumb={crumb}
      actions={<>
        {shown === null ? null : <span className="map-cite">{m.contract} <span className="mono">{shown.cite}</span>{m.dot(signed ? m.signed : m.notSigned)}</span>}
        <Button className="btn" data-primary busy={busy} disabled={view.proposal === null || busy} onClick={() => {
          if (view.proposal !== null) { submit({ edit: 'source_contract_proposal', source: view.source, digest: view.proposal.digest }, () => { setSaid(m.signedNow); }); }
        }}>{m.sign}</Button>
      </>}
    />
    <div className="map-verdict" role="status">
      <span className="map-verdict-main"><span className="map-mark" {...tone(verdict.tone)} aria-hidden="true">{verdict.mark}</span>{verdict.text}</span>
      {undecided === 0 ? null : <span className="map-guesses">{m.guesses(undecided)}</span>}
      <span className="map-by caption">{signed && view.proposal !== null ? sm.proposal(view.proposal.cite) : sm.placed(view.placed, view.kept)}</span>
    </div>
    {said === null ? null : <p className="caption" role="status">{said}</p>}
    <div className="map-body">
      <div className="map-list">
        {signed ? null : <p className="map-note">{sm.signFirst}</p>}
        {groups.map((g) => (
          <MapGroup key={g} title={sm.group(g)} tech={g}>
            {view.rows.filter((r) => r.group === g).map(row)}
          </MapGroup>
        ))}
      </div>
      <PayloadPreview
        label={sm.cameIn}
        tabs={{ label: sm.sourceViews, views: [{ id: 'came', label: sm.cameIn }, { id: 'waiting', label: sm.waitingCount(view.broken_total) }] }}
        view={pane}
        onView={setPane}
        source={pane === 'came' ? sm.cameInFrom : ''}
        items={pane === 'came' ? cameItems : view.broken.map((b) => ({ place: b.name, pieces: [{ text: b.why, field: null }] }))}
        highlight={pane === 'came' ? highlight : null}
        unavailable={pane === 'came'
          ? (came === null ? sm.cameInAsking : came.unavailable ?? (came.items.length === 0 ? sm.cameInNone : null))
          : (view.broken_total === 0 ? sm.noneWait : null)}
        foot={pane === 'came'
          ? (came === null || came.items.length === 0 ? null : sm.cameInFoot(came.items.length, came.total))
          : (view.broken_total === 0 ? null : sm.shown(view.broken.length, view.broken_total))}
      />
    </div>
  </>;
}
