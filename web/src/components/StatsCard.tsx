import { DetailList, type Fact } from './DetailList';
export function StatsCard({ rows }: { readonly rows: readonly Fact[] }) { return <div className="stats-card"><DetailList rows={rows} /></div>; }
