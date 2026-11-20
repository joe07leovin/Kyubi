// Settings: who is viewing, the theme and Log out, moved here from the top bar (v27). The rest
// of the settings are kept as one region that is not in this version.
import { useEngine, usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { DetailList } from '../../components/DetailList';
import { EmptyState } from '../../components/EmptyState';
import { Panel } from '../../components/Panel';
import { usePreferences } from '../../components/Preferences';
import { ScreenHeader } from '../../components/ScreenHeader';
import { en } from '../../strings/en';

const t = en.settings;

export function SettingsScreen() {
  const { logout } = useEngine();
  const { theme, setTheme } = usePreferences();
  const [viewer] = usePoll((client, signal) => client.viewer(signal), 'viewer');
  return <>
    <ScreenHeader title={t.title} />
    <div className="settings">
      <Panel title={t.viewer}>
        <Show state={viewer}>
          {(v) => (
            <div className="panel-body">
              <DetailList rows={[
                { label: t.person, value: v.person ?? en.viewer.unknown },
                { label: t.role, value: v.role ?? en.viewer.unknown },
                { label: t.otherRoles, value: v.roles.filter((r) => r !== v.role).join(', ') || en.absent },
              ]} />
              <p className="help">{t.otherRolesNote}</p>
            </div>
          )}
        </Show>
      </Panel>
      <Panel title={t.theme}>
        <div className="panel-body">
          <div className="seg" role="group" aria-label={t.theme}>
            <button type="button" aria-pressed={theme === 'light'} onClick={() => { setTheme('light'); }}>{t.light}</button>
            <button type="button" aria-pressed={theme === 'dark'} onClick={() => { setTheme('dark'); }}>{t.dark}</button>
          </div>
        </div>
      </Panel>
      <Panel title={t.session}>
        <div className="panel-body">
          <div className="acts"><button type="button" className="btn-2" disabled={logout === undefined} onClick={logout}>{t.logout}</button></div>
        </div>
      </Panel>
      <Panel title={t.rest}><EmptyState text={en.unavailable} /></Panel>
    </div>
  </>;
}
