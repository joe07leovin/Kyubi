// Settings: who is viewing, the theme and Log out, moved here from the top bar (v27), and Ask:
// who answers it. The rest of the settings arrive with their own screens.
import { useEngine, usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { DetailList } from '../../components/DetailList';
import { Panel } from '../../components/Panel';
import { usePreferences } from '../../components/Preferences';
import { ScreenHeader } from '../../components/ScreenHeader';
import { en } from '../../strings/en';
import { AskSetupSection } from './AskSetup';
import { InstallPackages } from '../../app/InstallPackages';

const t = en.settings;

export function SettingsScreen() {
  const { logout } = useEngine();
  const { theme, setTheme } = usePreferences();
  const [viewer] = usePoll((client, signal) => client.viewer(signal), 'viewer');
  const [choices] = usePoll((client, signal) => client.setupChoices(signal), 'setup_choices');
  return <>
    <ScreenHeader title={t.title} />
    <div className="settings">
      <Panel title={t.viewer}>
        <Show state={viewer}>
          {(v) => (
            <div className="panel-body">
              <DetailList rows={[
                { label: t.person, value: v.person },
                { label: t.role, value: v.role },
                { label: t.otherRoles, value: v.roles.filter((r) => r !== v.role).join(', ') },
              ]} />
              <p className="help">{t.otherRolesNote}</p>
            </div>
          )}
        </Show>
      </Panel>
      <Panel title={t.packages}>
        <div className="panel-body">
          <Show state={choices}>
            {(c) => c.adapters.length === 0 ? <p className="help">{t.noInstalled}</p> : (
              <DetailList rows={c.adapters.map((a) => ({ label: a.id, value: t.packageLine(a.version, a.direction) }))} />
            )}
          </Show>
          <h3 className="h3">{t.available}</h3>
          <InstallPackages id="settings-packages" groups={['plant', 'business', 'out']} />
        </div>
      </Panel>
      <Panel title={t.theme}>
        <div className="panel-body">
          <div className="seg" role="group" aria-label={t.theme}>
            <button type="button" aria-pressed={theme === 'light'} onClick={() => { setTheme('light'); }}>{t.light}</button>
            <button type="button" aria-pressed={theme === 'dark'} onClick={() => { setTheme('dark'); }}>{t.dark}</button>
          </div>
        </div>
      </Panel>
      <AskSetupSection />
      <Panel title={t.session}>
        <div className="panel-body">
          <div className="acts"><button type="button" className="btn-2" disabled={logout === undefined} onClick={logout}>{t.logout}</button></div>
        </div>
      </Panel>
    </div>
  </>;
}
