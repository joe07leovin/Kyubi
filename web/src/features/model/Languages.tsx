import { Show } from '../../app/Polled';
import { usePoll } from '../../app/engine';
import { useUrlState } from '../../app/url';
import { EmptyState } from '../../components/EmptyState';
import { en } from '../../strings/en';
import { LanguagesLayout } from './LanguagesLayout';
import { LanguageTermBrowser } from './LanguageTermBrowser';

export function Languages() {
  const [requested, setLanguage] = useUrlState('language');
  const [state] = usePoll((client, signal) => client.languagePacks(signal), 'language_packs');
  return <Show state={state}>{({ packs }) => {
    const first = packs[0];
    if (first === undefined) { return <EmptyState text={en.languages.noPacks} />; }
    const selected = requested === '' ? first.language : requested;
    const summaries = packs.map(({ language, coverage, outputs }) => ({
      tag: language, use: outputs.join(', '),
      filled: coverage.reduce((count, group) => count + group.accepted, 0),
      total: coverage.reduce((count, group) => count + group.total, 0),
    }));
    return <LanguagesLayout packs={summaries} selectedTag={selected} onSelect={setLanguage}
      detail={packs.some((pack) => pack.language === selected)
        ? <LanguageTermBrowser key={selected} language={selected} />
        : <EmptyState text={en.languages.missingPack(selected)} />} />;
  }}</Show>;
}
