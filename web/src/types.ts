export type Policy = {
  version: number;
  page_records: number;
  selection_records: number;
  query_max_bytes: number;
  poll_interval_ms: number;
  refresh_interval_ms: number;
  debounce_ms: number;
  theme: "paper" | "ink";
  density: "comfortable" | "compact";
};
export type Field = {
  id: string;
  label: string;
  help: string;
  required: boolean;
  max_bytes: number;
  default?: string;
  kind: {
    type: string;
    min?: number;
    max?: number;
    unit?: string;
    options?: { value: string; label: string }[];
  };
};
export type Adapter = {
  id: string;
  label: string;
  description: string;
  fields: Field[];
  actions: { id: string; label: string }[];
};
export type Workspace = {
  connections: { id: string; description: string }[];
  workspaceError?: string;
  readOnly?: boolean;
  adapters: Adapter[];
  notice: string;
  saved: boolean;
  revision: number;
  policy: Policy;
  hasDraft: boolean;
  total: number;
  capabilities: Record<string, boolean>;
};
export type Signal = {
  source: string;
  address: string;
  name: string;
  equipment: string;
  site: string;
  area: string;
  unit: string;
  uom: string;
  class: string;
  measure: string;
  batch_role: string;
  mapping: string;
  collect: string;
};
export type Catalogue = {
  records: Signal[];
  total: number;
  offset: number;
  pageSize: number;
  revision: number;
  scope: string;
};
export type Report = { summary: string; details: [string, string][] };
export type Review = { digest: string; report: Report };
export type Draft = { adapter: string; values: Record<string, string> };
export type SettingsEditor = {
  session?: string;
  adapter: Adapter;
  draft: Draft;
  immutable: string[];
  context: Report;
};
export type Entry = {
  reference: string;
  kind: string;
  at: number | null;
  source: string | null;
  channel: string | null;
  command: string | null;
  summary: string;
  details: [string, string][];
  links: string[];
  hash: string;
  business?: {
    scope: string;
    instance: string;
    entity: string;
    id: string;
    label: string;
    resource: string;
    status: string | null;
    deleted: boolean;
  } | null;
};
export type EvidencePage = {
  scopes?: string[];
  sources?: string[];
  entities?: string[];
  statuses?: string[];
  log: string;
  head: number | null;
  through: number | null;
  more: boolean;
  records: Entry[];
  qualification: string;
  index: string;
};
export type ReferencePage = {
  summary: string;
  total: number;
  entries: { label: string; class: string | null; details: string[] }[];
  editable: boolean;
};
