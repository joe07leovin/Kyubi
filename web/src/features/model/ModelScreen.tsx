import { useState } from 'react';
import { useAttention } from '../../app/Faults';
import { useSite, siteName } from '../../app/site';
import { useUrlState } from '../../app/url';
import { useEngine, usePages, usePoll } from '../../app/engine';
import { Panel } from '../../components/Panel';
import { ScreenHeader } from '../../components/ScreenHeader';
import { Unavailable } from '../../components/Unavailable';
import { ViewTabs } from '../../components/ViewTabs';
import { en } from '../../strings/en';
import { Naming, Words } from '../../app/Naming';
import { Plant } from './Plant';

const m = en.model;

export function ModelScreen() {
  const { settings } = useEngine();
  const [site] = useSite();
  const attention = useAttention();
  const [drawing, setDrawing] = useState(false);
  const [tab, setTab] = useUrlState('tab', window.location.hash.split('?')[0]?.endsWith('/naming') === true ? 'naming' : 'plant');
  const pages = usePages('naming');
  const [state, reload] = usePoll((client, signal) => client.unsure({ after: pages.after, limit: settings.page_items }, signal), `unsure:${pages.after ?? ''}`);
  const tabs = Object.entries(m.tabs).map(([id, label]) => ({ id, label: id === 'naming' && state.kind === 'ready' ? m.namingTab(state.data.total) : label }));
  return <>
    <ScreenHeader title={m.title} sub={en.r3.modelSub(site.kind === 'ready' ? siteName(site.data) : en.r2.unnamedSite)} actions={<button type="button" className={attention.visible || (tab === 'naming' && state.kind === 'ready' && state.data.total > 0) ? 'btn-2' : 'btn'} data-primary={attention.visible || (tab === 'naming' && state.kind === 'ready' && state.data.total > 0) ? undefined : true} onClick={() => { setDrawing(!drawing); }}>{en.r2.addDrawing}</button>} />
    {drawing ? <p role="status">{en.r3.drawingMissing}</p> : null}
    <ViewTabs label={m.sections} tabs={tabs} selected={tab} onSelect={setTab} />
    {tab === 'plant' ? <Plant /> : tab === 'naming' ? <div className="column"><Naming state={state} reload={reload} pages={pages} /><Words /></div> : <Panel title={tabs.find((item) => item.id === tab)?.label ?? m.title}><Unavailable /></Panel>}
  </>;
}
