export interface World {
  readonly url: string;
  readonly code: string;
  readonly ca: string;
  readonly dir: string;
  readonly device: string;
  readonly broker: { readonly host: string; readonly port: number; readonly user: string; readonly password: string };
  readonly log: () => string;
  readonly stop: () => void;
}
export function start(): Promise<World>;
export function step(text: string): void;
