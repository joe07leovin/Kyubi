import { useState } from 'react';
import { Refused } from '../../api/client';
import type { Invitation } from '../../api/types';
import { useEngine } from '../../app/engine';
import { Show } from '../../app/Polled';
import { siteName, useSite } from '../../app/site';
import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { ScreenHeader } from '../../components/ScreenHeader';
import { TextField } from '../../components/TextField';
import { en } from '../../strings/en';

const t = en.setup;

export function SiteEntry({ join }: { readonly join: boolean }) {
  const [site] = useSite();
  const { client, now } = useEngine();
  const [name, setName] = useState('');
  const [invitation, setInvitation] = useState<Invitation | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  async function invite() {
    if (busy || !name.trim()) { return; }
    setBusy(true);
    setProblem('');
    try { setInvitation(await client.inviteSite(name.trim())); }
    catch (error) { setProblem(error instanceof Refused ? en.refused[error.code] : en.unreachable.panel); }
    finally { setBusy(false); }
  }
  return <><ScreenHeader title={t.newSite} /><div className="site-entry">
    <section className="site-choice"><Icon name="site" /><h2>{t.anotherPlant}</h2><ol>{t.inviteSteps.map((step) => <li key={step}>{step}</li>)}</ol>
      {join ? <form onSubmit={(e) => { e.preventDefault(); void invite(); }}>
        {invitation ? <p role="status">{t.inviteCode} <code>{invitation.code}</code> <span className="help">{t.inviteExpires(en.at24(invitation.expires_at, now()))}</span></p> : <>
          <TextField id="invited-site" label={t.siteName} value={name} onChange={setName} error={problem || null} />
          <Button className="btn" type="submit" busy={busy} disabled={!name.trim()}>{t.createCode}</Button></>}
      </form> : <a className="btn" href="#/setup?start=join">{t.invitePlant}</a>}
    </section>
    <Show state={site}>{(view) => <section className="site-choice"><Icon name="settings" /><h2>{t.changePlant(siteName(view))}</h2>
      <p>{t.localPlant}</p><a className="btn-2" href="#/setup?step=name">{t.editSetup}</a></section>}</Show>
  </div></>;
}
