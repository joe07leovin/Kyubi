import { useState } from 'react';
import { useAttention } from '../../app/Faults';
import { useSite, siteName } from '../../app/site';
import { useUrlState } from '../../app/url';
import { Panel } from '../../components/Panel';
import { ScreenHeader } from '../../components/ScreenHeader';
import { Unavailable } from '../../components/Unavailable';
import { ViewTabs } from '../../components/ViewTabs';
import { NameGroups } from '../../app/NameGroups';
import { en } from '../../strings/en';
import { Naming, Words, useUnsure } from '../../app/Naming';
import { Drawings } from './Drawings';
import { Plant } from './Plant';
import { Schemas } from './Schemas';

const m = en.model;

export function ModelScreen() {
  const [site] = useSite();
  const attention = useAttention();
  const [drawing, setDrawing] = useState(false);
  const [tab, setTab] = useUrlState('tab', window.location.hash.split('?')[0]?.endsWith('/naming') === true ? 'naming' : 'plant');
  const naming = useUnsure();
  const { state } = naming;
  const tabs = Object.entries(m.tabs).map(([id, label]) => ({ id, label: id === 'naming' && state.kind === 'ready' ? m.namingTab(state.data.total) : label }));
  return <>
    <ScreenHeader title={m.title} sub={en.r3.modelSub(site.kind === 'ready' ? siteName(site.data) : en.r2.unnamedSite)} actions={<button type="button" className={attention.visible || (tab === 'naming' && state.kind === 'ready' && state.data.total > 0) ? 'btn-2' : 'btn'} data-primary={attention.visible || (tab === 'naming' && state.kind === 'ready' && state.data.total > 0) ? undefined : true} onClick={() => { setDrawing(!drawing); }}>{en.r2.addDrawing}</button>} />
    {drawing ? <p role="status">{en.r3.drawingMissing}</p> : null}
    <ViewTabs label={m.sections} tabs={tabs} selected={tab} onSelect={setTab} />
    {tab === 'plant' ? <Plant /> : tab === 'schemas' ? <Schemas /> : tab === 'drawings' ? <Drawings /> : tab === 'naming' ? <div className="column"><NameGroups /><Naming {...naming} /><Words /></div> : <Panel title={tabs.find((item) => item.id === tab)?.label ?? m.title}><Unavailable /></Panel>}
  </>;
}
