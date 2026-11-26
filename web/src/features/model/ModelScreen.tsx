import { useUrlState } from '../../app/url';
import { ScreenHeader } from '../../components/ScreenHeader';
import { TabPanel } from '../../components/TabPanel';
import { NameGroups } from '../../app/NameGroups';
import { en } from '../../strings/en';
import { Naming, Words, useUnsure } from '../../app/Naming';
import { Drawings } from './Drawings';
import { Plant } from './Plant';
import { Schemas } from './Schemas';

const m = en.model;
const BUILT = new Set(['plant', 'schemas', 'drawings', 'naming']);

export function ModelScreen() {
  const [tab, setTab] = useUrlState('tab', window.location.hash.split('?')[0]?.endsWith('/naming') === true ? 'naming' : 'plant');
  const naming = useUnsure();
  const { state } = naming;
  // A document opened as its file has its own one action (v27 documents-plc.html): no page action.
  const [opened] = useUrlState('document');
  const fileOpen = tab === 'drawings' && opened !== '';
  // Only the tabs Kyubi has (owner 2026-11-22: hide what isn't there).
  const tabs = Object.entries(m.tabs).filter(([id]) => BUILT.has(id)).map(([id, label]) => ({ id, label: id === 'naming' && state.kind === 'ready' ? m.namingTab(state.data.total) : label }));
  return <>
    <ScreenHeader title={m.title} actions={fileOpen ? undefined : <a className={(tab === 'naming' && state.kind === 'ready' && state.data.total > 0) ? 'btn-2' : 'btn'} data-primary={(tab === 'naming' && state.kind === 'ready' && state.data.total > 0) ? undefined : true} href="#/model?tab=drawings">{en.r2.addDrawing}</a>} />
    <TabPanel placement="page" label={m.sections} tabs={tabs} selected={tab} onSelect={setTab}>
      {tab === 'schemas' ? <Schemas /> : tab === 'drawings' ? <Drawings /> : tab === 'naming' ? <div className="column"><NameGroups /><Naming {...naming} /><Words /></div> : <Plant />}
    </TabPanel>
  </>;
}
