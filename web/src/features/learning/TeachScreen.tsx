// Teach something new (v27 teach.html): the ways in, each in its own region. The learning packs
// on this box are listed like packages; picking one opens it on Learning. Asking Kyubi to propose
// a set-up, templates and bring-your-own models are not in this version: their regions stay,
// marked so.
import { useLearning } from '../../app/learning';
import { Show } from '../../app/Polled';
import { AdapterCards } from '../../components/AdapterCards';
import { EmptyState } from '../../components/EmptyState';
import { ScreenHeader } from '../../components/ScreenHeader';
import { Unavailable } from '../../components/Unavailable';
import { en } from '../../strings/en';

const t = en.teach;

export function TeachScreen() {
  const [state] = useLearning();
  return <>
    <ScreenHeader title={t.title} breadcrumb={<a className="more" href="#/learning">{en.learning.title}</a>} />
    <section className="teach" aria-label={t.ask}>
      <h2 className="caption">{t.ask}</h2>
      <Unavailable />
    </section>
    <section className="teach" aria-label={t.templates}>
      <h2 className="caption">{t.templates}</h2>
      <Unavailable />
    </section>
    <Show state={state}>
      {(view) => (
        <section className="teach" aria-label={t.packList}>
          <h2 className="caption">{t.packs(view.packs.length)}</h2>
          {view.packs.length === 0 ? <EmptyState text={t.noPacks} /> : (
            <AdapterCards
              label={t.packList}
              selected={null}
              onPick={(id) => { window.location.hash = `#/learning?pack=${encodeURIComponent(id)}`; }}
              cards={view.packs.map((pack) => ({ id: pack.id, title: pack.label, version: t.installed(en.learning.kinds[pack.kind]), description: pack.description, tags: pack.inputs }))}
            />
          )}
        </section>
      )}
    </Show>
    <section className="teach" aria-label={t.own}>
      <h2 className="caption">{t.own}</h2>
      <Unavailable />
    </section>
  </>;
}
