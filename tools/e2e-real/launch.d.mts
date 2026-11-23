export interface World {
  readonly url: string;
  readonly code: string;
  readonly ca: string;
  readonly dir: string;
  readonly device: string;
  readonly broker: { readonly host: string; readonly port: number; readonly user: string; readonly password: string };
  readonly webhook: { readonly url: string; readonly bodies: () => readonly unknown[] };
  readonly log: () => string;
  readonly stop: () => void;
}
export function start(): Promise<World>;
export function step(text: string): void;
export function typedAt(bodies: readonly unknown[], point: string): string | null;
