// What goes where for one output (docs/designs/output-mapping.md): Kyubi's model on the left,
// the output's own fields on the right, a line between each mapped pair. A person changes a line
// here; it is reviewed and applied as the contract's next version. The fit says whether the
// output takes everything the model holds; a pause says why the host holds its deliveries.
import { useState } from 'react';
import type { ArrivedRow, OutputContractView, FitView } from '../../api/types';
import { useEngine, usePoll } from '../../app/engine';
import { refusedText, useEngineChange } from '../../app/change';
import { within } from '../../lib/timers';
import { Button } from '../../components/Button';
import { Plate } from '../../components/Plate';
import { tone, type StateTone } from '../../components/State';
import { en } from '../../strings/en';

const c = en.contract;

function fitTone(fit: FitView): StateTone {
  switch (fit.state) {
    case 'takes_everything': return 'ok';
    case 'loses': return 'warn';
    case 'cant_take': return 'fault';
    case 'unknown': return 'none';
  }
}

function fitText(fit: FitView): string {
  switch (fit.state) {
    case 'takes_everything': return c.fit.takes_everything;
    case 'loses': return c.fit.loses(fit.parts);
    case 'cant_take': return c.fit.cant_take(fit.why);
    case 'unknown': return c.fit.unknown;
  }
}

export function OutputContract({ output }: { readonly output: string }) {
  const [polled, reload] = usePoll((client, signal) => client.outputContracts(signal), 'output-contracts');
  const view = polled.kind === 'ready' ? polled.data.outputs.find((o) => o.output === output) ?? null : null;
  return view === null ? null : <><ContractMap view={view} reload={reload} /><Arrived output={output} /></>;
}

/** What actually landed at the target, read back on request (it starts the output's package):
 * newest first, one page at a time, never polled. */
export function Arrived({ output }: { readonly output: string }) {
  const { client } = useEngine();
  const [busy, setBusy] = useState(false);
  const [rows, setRows] = useState<readonly ArrivedRow[] | null>(null);
  const [next, setNext] = useState<string | null>(null);
  const [said, setSaid] = useState<string | null>(null);
  const read = (after: string | null) => {
    if (busy) {
      return;
    }
    setBusy(true);
    void client.outputArrived(output, after)
      .then((view) => {
        setSaid(view.unavailable);
        setRows((before) => (after === null ? view.items : [...(before ?? []), ...view.items]));
        setNext(view.next);
      }, () => { setSaid(en.refused.unavailable); })
      .finally(() => { setBusy(false); });
  };
  const a = c.arrived;
  return (
    <Plate title={a.title} className="arrived" action={<Button busy={busy} onClick={() => { read(null); }}>{a.read}</Button>}>
      <p className="caption">{a.note}</p>
      {said === null ? null : <p className="contract-fit" {...tone('warn')} role="status">{said}</p>}
      {rows === null ? null : rows.length === 0 && said === null ? <p>{a.empty}</p> : (
        <ol className="arrived-rows">
          {rows.map((row, index) => <li key={`${row.place}#${String(index)}`}><span className="caption">{row.place}</span><code>{row.text}</code></li>)}
        </ol>
      )}
      {next === null ? null : <Button busy={busy} onClick={() => { read(next); }}>{a.older}</Button>}
    </Plate>
  );
}

export function ContractMap({ view, reload }: { readonly view: OutputContractView; readonly reload: () => void }) {
  const { client, settings } = useEngine();
  const change = useEngineChange();
  const [busy, setBusy] = useState<string | null>(null);
  const [said, setSaid] = useState<string | null>(null);
  const [picked, setPicked] = useState<Readonly<Record<string, string>>>({});
  const lines = view.contract?.lines ?? [];
  const submit = (key: string, edit: Parameters<typeof client.reviewSetup>[1]) => {
    if (busy !== null) {
      return;
    }
    setBusy(key);
    setSaid(null);
    void within(settings.change_wait_ms, (signal) => client.setupDraft(signal))
      .then((draft) => change(() => client.reviewSetup(draft.view, edit).then((review) => client.applySetup(review))))
      .then((outcome) => {
        setSaid(outcome.kind === 'done' ? c.saved : outcome.kind === 'refused' ? refusedText(outcome) : en.refused.unavailable);
        reload();
      }, () => { setSaid(en.refused.unavailable); })
      .finally(() => { setBusy(null); });
  };
  return (
    <Plate title={c.title} className="contract">
      <p className="contract-fit" {...tone(fitTone(view.fit))}>{fitText(view.fit)}</p>
      {view.paused === null ? null : <p className="contract-paused" {...tone('fault')} role="status">{view.paused}</p>}
      {view.proposal === null ? null : (
        <div className="contract-proposal" {...tone('warn')}>
          <p>{c.proposal(view.proposal.cite)}</p>
          <Button className="btn-2" busy={busy === 'proposal'} onClick={() => { submit('proposal', { edit: 'contract_proposal', output: view.output }); }}>{c.signProposal}</Button>
        </div>
      )}
      {view.contract === null ? <p className="caption">{c.none}</p> : <>
        <p className="caption mono">{c.cite(view.contract.cite)}</p>
        <div className="contract-map" role="table" aria-label={c.title}>
          <div role="row" className="contract-row contract-head">
            <span role="columnheader">{c.model}</span><span aria-hidden="true" /><span role="columnheader">{c.output}</span><span aria-hidden="true" />
          </div>
          {view.fields.map((field) => {
            const line = lines.find((l) => l.field === field.name) ?? null;
            const choice = picked[field.name] ?? line?.part ?? '';
            const changed = choice !== (line?.part ?? '');
            return (
              <div role="row" className="contract-row" key={field.name} data-mapped={line === null ? 'no' : 'yes'}>
                <span role="cell">
                  <label className="sr-only" htmlFor={`part-${field.name}`}>{c.change}</label>
                  <select id={`part-${field.name}`} className="input" value={choice} onChange={(e) => { setPicked({ ...picked, [field.name]: e.target.value }); }}>
                    <option value="">{c.notSent}</option>
                    {view.parts.map((p) => <option key={p.name} value={p.name}>{p.name}</option>)}
                  </select>
                </span>
                <span role="cell" className="contract-line" aria-hidden="true" />
                <span role="cell" className="mono">{field.name}{field.required ? <span className="caption">{c.dot(c.required)}</span> : null}{line === null ? null : <span className="caption">{c.dot(c.by(line.by))}</span>}</span>
                <span role="cell">{changed ? <Button className="btn-3" busy={busy === field.name} onClick={() => { submit(field.name, { edit: 'contract_line', output: view.output, field: field.name, part: choice === '' ? null : choice }); }}>{c.save}</Button> : null}</span>
              </div>
            );
          })}
        </div>
      </>}
      {said === null ? null : <p className="caption" role="status">{said}</p>}
    </Plate>
  );
}
