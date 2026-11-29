// Settings › Ask: who answers Ask (Claude with a key, a model on this computer, or off), why Ask
// cannot answer now, and what is still the owner's to do. Choosing is one reviewed change on the
// site settings this page read; a key is sent once, kept in the engine's secret store, and never
// shown again (the field is write-only and emptied after saving).
import { Button } from '../../components/Button';
import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef, useState } from 'react';
import type { AskProvider, AskSetupView } from '../../api/types';
import { useEngineChange, type Outcome } from '../../app/change';
import { useEngine, usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { useUrlState } from '../../app/url';
import { ChoiceCards } from '../../components/ChoiceCards';
import { Panel } from '../../components/Panel';
import { TextField } from '../../components/TextField';
import { en } from '../../strings/en';
import { queryKeys } from '../../api/queryKeys';

const t = en.settings.ask;
type Choosable = Exclude<AskProvider, 'other'>;

/** The Ask section of Settings; the page scrolls to it when the address names it. */
export function AskSetupSection() {
  const [state] = usePoll((client, signal) => client.askSetup(signal), 'ask-setup');
  const [section] = useUrlState('section');
  const here = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const node = here.current;
    // Not every browser engine draws (the test one has no scrolling).
    if (section === 'ask' && node !== null && typeof node.scrollIntoView === 'function') {
      node.scrollIntoView({ block: 'start' });
    }
  }, [section]);
  return (
    <div id="ask" ref={here}>
      <Panel title={t.title}>
        <Show state={state}>{(view) => <AskSetupForm key={view.view} view={view} />}</Show>
      </Panel>
    </div>
  );
}

function AskSetupForm({ view }: { readonly view: AskSetupView }) {
  const { client } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const [chosen, setChosen] = useState<Choosable>(view.provider === 'other' ? 'off' : view.provider);
  const [key, setKey] = useState('');
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Outcome | null>(null);
  const needsKey = chosen === 'claude' && !view.key_stored && key === '';
  const same = chosen === view.provider && key === '';
  const save = (event: { preventDefault: () => void }) => {
    event.preventDefault();
    setBusy(true);
    setSaid(null);
    const sent = chosen === 'claude' && key !== '' ? key : null;
    void engineChange(() => client.reviewAskSetup(view.view, chosen, sent).then((review) => client.applyAskSetup(review))).then(async (outcome) => {
      setKey('');
      setBusy(false);
      setSaid(outcome);
      await cache.invalidateQueries({ queryKey: queryKeys.view('ask-setup') });
    });
  };
  const flag = (id: AskProvider) => (view.provider === id ? en.setup.inUse : null);
  return (
    <form className="panel-body" onSubmit={save}>
      <p className={view.ready || view.provider === 'off' ? 'help' : 'field-problem'} role="status">{view.ready ? t.ready : view.reason}</p>
      {view.provider === 'other' ? <p className="help">{en.list([t.other, t.otherNote])}</p> : null}
      <ChoiceCards
        label={t.provider}
        name="ask-provider"
        selected={chosen}
        onSelect={(id) => { setChosen(id === 'claude' || id === 'local' ? id : 'off'); }}
        choices={[
          { id: 'claude', title: t.claude, detail: <span>{t.claudeDetail}</span>, flag: view.key_stored ? t.keyKept : flag('claude') },
          { id: 'local', title: t.local, detail: <span>{t.localDetail}</span>, flag: flag('local') },
          { id: 'off', title: t.off, detail: <span>{t.offDetail}</span>, flag: flag('off') },
        ]}
      />
      {chosen !== 'claude' ? null : (
        <>
          <TextField id="ask-key" label={t.key} type="password" autoComplete="off" value={key} onChange={setKey} />
          <p className="help">{view.key_stored ? t.keyStored : t.keyNew}</p>
        </>
      )}
      {view.owner_steps.length === 0 ? null : (
        <div>
          <p className="caption">{t.yourStep}</p>
          {view.owner_steps.map((step) => <p key={step}>{step}</p>)}
        </div>
      )}
      <p className="help">{t.uploads(view.upload_bytes, view.upload_types.join(', '))}</p>
      {said === null ? null : said.kind === 'done'
        ? <p role="status">{t.saved}</p>
        : <p className="field-problem" role="alert">{said.kind === 'unreachable' ? en.unreachable.title : t.refused(said.code)}</p>}
      <div className="acts">
        <Button type="submit" className="btn" data-primary disabled={needsKey || same} busy={busy}>{t.apply}</Button>
      </div>
    </form>
  );
}
