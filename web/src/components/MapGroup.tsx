import { useId, type ReactNode } from 'react';

/** One of the far side's own objects on a map (a table, a card class, a topic, a message body):
 * its name in words, its technical name small and mono, what one of it is made for ("one per
 * machine"), and its rows; or a note saying why the map does not fill it. */
export function MapGroup({ title, tech, feed, note, children }: {
  readonly title: string;
  readonly tech?: string | null | undefined;
  readonly feed?: string | null | undefined;
  readonly note?: ReactNode;
  readonly children?: ReactNode;
}) {
  const id = useId();
  return (
    <section className="map-group" aria-labelledby={id}>
      <div className="map-group-head">
        <h3 id={id}>{title}</h3>
        {tech === null || tech === undefined || tech === '' ? null : <span className="mono">{tech}</span>}
        {feed === null || feed === undefined ? null : <span className="map-feed">{feed}</span>}
      </div>
      {note === undefined || note === null ? null : <p className="map-note">{note}</p>}
      {children}
    </section>
  );
}
