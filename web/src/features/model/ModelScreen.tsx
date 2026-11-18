import { useUrlState } from '../../app/url';
import { useEngine, usePages, usePoll } from '../../app/engine';
import { Panel } from '../../components/Panel';
import { ScreenHeader } from '../../components/ScreenHeader';
import { Unavailable } from '../../components/Unavailable';
import { ViewTabs } from '../../components/ViewTabs';
import { en } from '../../strings/en';
import { Naming, Words } from './Naming';
import { Plant } from './Plant';

const m = en.model;

export function ModelScreen() {
  const { settings } = useEngine();
  const [tab, setTab] = useUrlState('tab', window.location.hash.split('?')[0]?.endsWith('/naming') === true ? 'naming' : 'plant');
  const pages = usePages('naming');
  const [state, reload] = usePoll((client, signal) => client.unsure({ after: pages.after, limit: settings.page_items }, signal), `unsure:${pages.after ?? ''}`);
  const tabs = Object.entries(m.tabs).map(([id, label]) => ({ id, label: id === 'naming' && state.kind === 'ready' ? m.namingTab(state.data.total) : label }));
  return <>
    <ScreenHeader title={m.title} sub={m.sub} actions={<details><summary>{en.r2.addDrawing}</summary><p>{en.unavailable}</p></details>} />
    <ViewTabs label={m.sections} tabs={tabs} selected={tab} onSelect={setTab} />
    {tab === 'plant' ? <Plant /> : tab === 'naming' ? <div className="column"><Naming state={state} reload={reload} pages={pages} /><Words /></div> : <Panel title={tabs.find((item) => item.id === tab)?.label ?? m.title}><Unavailable /></Panel>}
  </>;
}
