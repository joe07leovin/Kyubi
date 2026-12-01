// PROTOTYPE (main-work/setup-prototype): Plant knowledge (step 3), before Sources. Drawings, PLC
// exports and documents build the model first; sources then attach their tags to it. Without
// documents, a person describes the plant in words and Kyubi proposes parts with their evidence.
// Nothing enters the model until a person confirms it. Answered by the browser checks' fake only.
import { useState } from 'react';
import type { KnowledgeFile, KnowledgeMachine, KnowledgeProposal, PlantKnowledgeView } from '../../api/types';
import { useEngine, usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { DetailList } from '../../components/DetailList';
import { InlineAsk } from '../../components/InlineAsk';
import { Plate } from '../../components/Plate';
import { Stack } from '../../components/Stack';
import { StatusBadge } from '../../components/StatusBadge';
import { Table } from '../../components/Table';
import { DropAnywhere, Upload } from '../../components/Upload';
import { en } from '../../strings/en';
import { StepFoot } from './StepPage';
import { usePrototypeChange, type PrototypeChange } from './prototypeChange';

const t = en.setup.knowledge;
const VIEW = 'plant_knowledge';

export function KnowledgeStep({ back, onDone }: { readonly back: () => void; readonly onDone: () => void }) {
  const [polled] = usePoll((client, signal) => client.plantKnowledge(signal), VIEW);
  const change = usePrototypeChange(VIEW);
  return (
    <Show state={polled}>
      {(view) => {
        switch (view.phase) {
          case 'empty':
            return <Empty view={view} change={change} back={back} />;
          case 'reading':
            return <Reading key={view.digest} view={view} change={change} back={back} />;
          case 'confirmed':
            return <Confirmed view={view} back={back} onDone={onDone} />;
          case 'words':
            return <Words key={view.digest} view={view} change={change} back={back} onDone={onDone} />;
        }
      }}
    </Show>
  );
}

/** Nothing given yet: what Kyubi reads, the way to give it, and the way on without documents. */
function Empty({ view, change, back }: { readonly view: PlantKnowledgeView; readonly change: PrototypeChange; readonly back: () => void }) {
  const { client } = useEngine();
  return (
    <DropAnywhere client={client}>
      <div className="step-form">
        <p>{t.lead}</p>
        <Upload client={client} from="setup:knowledge" label={t.choose} help={false} />
        <p className="help">{t.dropHelp}</p>
        <Plate title={t.reads}>
          <DetailList rows={view.readers.map((r) => ({ label: r.kind, value: r.formats }))} />
        </Plate>
        <p>{t.noDocsLead}</p>
        <p className="help">{t.later}</p>
        <StepFoot back={back} label={t.noDocs} disabled={false} busy={change.busy} problem={change.problem}
          onGo={() => { change.send((c) => c.knowledgeChange({ change: 'no_documents' })); }} />
      </div>
    </DropAnywhere>
  );
}

function FileFound({ file }: { readonly file: KnowledgeFile }) {
  if (file.refused !== null) {
    return <Stack gap="tight"><span><strong>{t.notRead}</strong> {file.refused.reason}</span><span className="help">{file.refused.fix}</span></Stack>;
  }
  if (file.percent !== null) {
    return <span className="help">{t.reading(file.percent)}</span>;
  }
  return <span>{file.found}</span>;
}

function Files({ files }: { readonly files: readonly KnowledgeFile[] }) {
  return (
    <Table
      caption={t.files(files.length)}
      rows={files}
      rowKey={(f) => f.name}
      rowTone={(f) => (f.refused === null ? 'none' : 'warn')}
      columns={[
        { key: 'file', header: t.fileColumns.file, cell: (f) => <Stack gap="tight"><span className="mono">{f.name}</span><span className="help">{t.fileMeta(f.bytes, f.pages)}</span></Stack> },
        { key: 'kind', header: t.fileColumns.kind, cell: (f) => f.kind },
        { key: 'found', header: t.fileColumns.found, cell: (f) => <FileFound file={f} /> },
      ]}
    />
  );
}

/** Files read (or not, with why) and the machines they name, grouped by area: sure ones ticked. */
function Reading({ view, change, back }: { readonly view: PlantKnowledgeView; readonly change: PrototypeChange; readonly back: () => void }) {
  const { client } = useEngine();
  const [ticked, setTicked] = useState<ReadonlySet<string>>(() => new Set(view.machines.filter((m) => m.sure).map((m) => m.name)));
  const total = view.areas.reduce((n, a) => n + a.machines, 0);
  const unsure = view.machines.filter((m) => !m.sure).length;
  const shown = view.machines.length;
  const confirming = ticked.size + view.areas.reduce((n, a) => n + a.not_listed, 0);
  const listed = new Map(view.areas.map((a) => [a.name, a]));
  return (
    <DropAnywhere client={client}>
      <div className="step-form">
        <Plate title={t.files(view.files.length)}>
          <Files files={view.files} />
          <Upload client={client} from="setup:knowledge" label={t.choose} help={false} />
        </Plate>
        <Plate title={t.found(total)} action={<span className="help">{t.sureSplit(total - unsure, unsure)}</span>}>
          <Table<KnowledgeMachine>
            caption={t.found(total)}
            density="compact"
            rows={view.machines}
            rowKey={(m) => m.name}
            rowTone={(m) => (m.sure ? 'none' : 'warn')}
            select={{ selected: ticked, onChange: setTicked, label: (m) => t.confirmOf(m.name), allLabel: t.allOf }}
            group={{
              of: (m) => m.area,
              title: (area) => t.areaLine(area, listed.get(area)?.machines ?? 0),
              footer: (area) => { const more = listed.get(area)?.not_listed ?? 0; return more === 0 ? null : <span className="help">{t.notListed(more)}</span>; },
            }}
            columns={[
              { key: 'machine', header: t.machineColumns.machine, cell: (m) => <Stack gap="tight"><span className="mono">{m.name}</span>{m.note === null ? null : <span className="help">{m.note}</span>}</Stack> },
              { key: 'kind', header: t.machineColumns.kind, cell: (m) => (m.sure ? m.kind : t.notSure(m.kind)) },
              { key: 'from', header: t.machineColumns.from, cell: (m) => <Stack gap="tight"><span>{m.from}</span>{m.why === null ? null : <span className="help">{m.why}</span>}</Stack> },
            ]}
          />
        </Plate>
        <p className="help">{t.waitNote(shown - ticked.size)}</p>
        <StepFoot back={back} label={t.confirmMachines(confirming)} disabled={confirming === 0} busy={change.busy} problem={change.problem}
          onGo={() => { change.send((c) => c.knowledgeChange({ change: 'confirm_machines', machines: [...ticked] })); }} />
      </div>
    </DropAnywhere>
  );
}

/** Sealed into the model: who confirmed, the model by area, the files not read, what Sources does next. */
function Confirmed({ view, back, onDone }: { readonly view: PlantKnowledgeView; readonly back: () => void; readonly onDone: () => void }) {
  const { now } = useEngine();
  const refused = view.files.filter((f) => f.refused !== null);
  return (
    <div className="step-form">
      {view.confirmed === null ? null : (
        <p role="status"><StatusBadge tone="ok" label={t.confirmedBand(view.confirmed.machines, view.confirmed.by, en.at24(view.confirmed.at_ms, now()))} /> <a href="#/model">{t.seeModel}</a></p>
      )}
      <Plate title={t.soFar}>
        <Table
          caption={t.soFar}
          rows={view.areas}
          rowKey={(a) => a.name}
          columns={[
            { key: 'area', header: t.areaColumns.area, cell: (a) => a.name },
            { key: 'machines', header: t.areaColumns.machines, align: 'end', cell: (a) => <span className="figure">{a.machines}</span> },
            { key: 'tags', header: t.areaColumns.tags, align: 'end', cell: (a) => (a.tags === 0 ? <span className="help">{t.noTags}</span> : <span className="figure">{a.tags}</span>) },
          ]}
        />
        {refused.length === 0 ? null : (
          <details className="disclosure">
            <summary><span className="disclosure-title">{t.notReadFiles(refused.length)}</span></summary>
            <div className="disclosure-body">
              <Files files={refused} />
              <p className="help">{t.addAgain}</p>
            </div>
          </details>
        )}
      </Plate>
      <Plate title={t.nextInSources}>
        <p>{t.attachLine}</p>
        <p className="help">{t.noMachineOfItsOwn}</p>
      </Plate>
      <StepFoot back={back} label={en.setup.nextTo(en.setup.step.sources)} disabled={false} onGo={onDone} />
    </div>
  );
}

/** No documents: the plant described in words, proposals with their evidence to confirm or correct. */
function Words({ view, change, back, onDone }: { readonly view: PlantKnowledgeView; readonly change: PrototypeChange; readonly back: () => void; readonly onDone: () => void }) {
  const [ticked, setTicked] = useState<ReadonlySet<string>>(() => new Set(view.proposals.filter((p) => p.sure).map((p) => p.id)));
  const sure = view.proposals.filter((p) => p.sure).length;
  const ask = { busy: change.busy, said: view.said === null ? null : t.yourWords(view.said), run: (sentence: string) => { change.send((c) => c.knowledgeChange({ change: 'describe', sentence })); } };
  return (
    <div className="step-form">
      <p>{t.wordsLead}</p>
      <InlineAsk id="plant-words" label={t.describe} placeholder={t.describeExample} button={t.propose} ask={ask} />
      <p className="help">{t.describeHelp}</p>
      {view.proposals.length === 0 ? null : (
        <Plate title={t.proposed(view.proposals.length)} action={<span className="help">{t.sureSplit(sure, view.proposals.length - sure)}</span>}>
          <Table<KnowledgeProposal>
            caption={t.proposed(view.proposals.length)}
            rows={view.proposals}
            rowKey={(p) => p.id}
            rowTone={(p) => (p.sure ? 'none' : 'warn')}
            select={{ selected: ticked, onChange: setTicked, label: (p) => t.confirmOf(p.part), allLabel: t.allOf }}
            columns={[
              { key: 'part', header: t.proposalColumns.part, cell: (p) => <Stack gap="tight"><span>{p.sure ? p.part : t.notSure(p.part)}</span><span className="help">{p.line}</span></Stack> },
              { key: 'evidence', header: t.proposalColumns.evidence, cell: (p) => <Stack gap="tight"><span>{t.yourWords(p.evidence)}</span>{p.note === null ? null : <span className="help">{p.note}</span>}</Stack> },
              { key: 'act', header: '', align: 'end', cell: (p) => <a className="linkish" href="#/decisions" aria-label={p.sure ? t.correctOf(p.part) : t.answerOf(p.part)}>{p.sure ? t.correct : t.answer}</a> },
            ]}
          />
        </Plate>
      )}
      <Plate title={t.afterSources}>
        <DetailList rows={view.later.map((l) => ({ label: l.label, value: l.text }))} />
        <p className="help">{t.afterHelp}</p>
        <p className="help">{t.documentsWin}</p>
      </Plate>
      <p className="help">{t.proposalsWait}</p>
      <StepFoot back={back} label={t.confirmParts(ticked.size)} disabled={false} busy={change.busy} problem={change.problem}
        onGo={() => { if (ticked.size === 0) { onDone(); return; } change.send((c) => c.knowledgeChange({ change: 'confirm_proposals', proposals: [...ticked] }), onDone); }} />
    </div>
  );
}
