import type { ReactNode } from 'react';

export interface BannerProps {
  readonly tone: 'fault' | 'warn' | 'ok';
  readonly title: string;
  readonly children?: ReactNode;
}

/** A band across the page for something every screen must show, such as no answer from Kyubi. */
export function Banner({ tone, title, children }: BannerProps) {
  return (
    <section className={`band band-${tone}`} role={tone === 'fault' ? 'alert' : 'status'} aria-label={title}>
      <span className={`mark mark-${tone}`} aria-hidden="true" />
      <div>
        <p className="h3">{title}</p>
        {children}
      </div>
    </section>
  );
}
