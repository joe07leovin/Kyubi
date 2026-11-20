// Decisions: one place for what a person decides (v27 decisions.html). Today Kyubi holds one
// kind, the names it is not sure of, so the screen is that list: the same naming table Model
// and the set-up Form show, on the same engine view.
import { Naming, useUnsure } from '../../app/Naming';
import { ScreenHeader } from '../../components/ScreenHeader';
import { en } from '../../strings/en';

export function DecisionsScreen() {
  const naming = useUnsure();
  const { state } = naming;
  return <>
    <ScreenHeader title={en.nav.decisions} sub={state.kind === 'ready' ? en.shell.decisions(state.data.total) : undefined} />
    <Naming {...naming} />
  </>;
}
