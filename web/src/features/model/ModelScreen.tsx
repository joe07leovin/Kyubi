import { useEffect } from 'react';
import { useUrlState } from '../../app/url';
import { ScreenHeader } from '../../components/ScreenHeader';
import { TabPanel } from '../../components/TabPanel';
import { useWaitingTagCount } from '../../app/decisions';
import { en } from '../../strings/en';
import { Drawings } from './Drawings';
import { LanguageTermBrowser } from './LanguageTermBrowser';
import { Plant } from './Plant';
import { Schemas } from './Schemas';

const m = en.model;
const BUILT = new Set(['plant', 'schemas', 'drawings']);

export function ModelScreen() {
  const [tab, setTab] = useUrlState('tab', window.location.hash.split('?')[0]?.endsWith('/naming') === true ? 'naming' : 'plant');
  const [openedDocument] = useUrlState('document');
  const [language] = useUrlState('language');
  const waiting = useWaitingTagCount();
  useEffect(() => {
    if (tab === 'naming') { window.location.replace('#/site?tab=tags'); }
  }, [tab]);
  const tabs = Object.entries(m.tabs).filter(([id]) => BUILT.has(id)).map(([id, label]) => ({ id, label }));
  if (language !== '') { tabs.push({ id: 'languages', label: en.languages.title }); }
  return <>
    <ScreenHeader title={m.title} actions={(tab !== 'drawings' || openedDocument === '') && waiting !== undefined && waiting > 0 ? <a href="#/site?tab=tags">{en.tags.waiting(waiting)}</a> : undefined} />
    <TabPanel placement="page" label={m.sections} tabs={tabs} selected={tab} onSelect={setTab}>
      {tab === 'languages' && language !== '' ? <LanguageTermBrowser key={language} language={language} /> : tab === 'schemas' ? <Schemas /> : tab === 'drawings' ? <Drawings /> : <Plant />}
    </TabPanel>
  </>;
}
