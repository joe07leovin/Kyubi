export interface WalkWorld {
  readonly url: string;
  readonly code: string;
  readonly dir: string;
  readonly broker: { readonly host: string; readonly port: number; readonly user: string; readonly password: string };
  readonly database: { readonly host: string; readonly port: number; readonly name: string; readonly user: string; readonly password: string };
  readonly log: () => string;
  readonly stop: () => void;
}
export const GROUP: string;
export const NODE: string;
export const DEVICE: string;
export const TAGS: readonly string[];
export function start(): Promise<WalkWorld>;
export function step(text: string): void;
export function psql(sql: string): string;
export function database(): WalkWorld['database'];
