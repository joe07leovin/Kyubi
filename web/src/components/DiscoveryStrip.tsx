import { en } from '../strings/en';
export function DiscoveryStrip({ title, children }: { readonly title: string; readonly children?: React.ReactNode }) {
  return <section className="discovery-strip" aria-label={title}><h3 className="h3">{title}</h3>{children ?? <p className="help">{en.unavailable}</p>}</section>;
}
