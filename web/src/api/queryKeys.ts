// Every key of the one server-state cache, typed and made here only: a screen never spells a
// key itself, so two screens cannot mean the same data with different keys.

export const queryKeys = {
  /** Everything read from the engine: invalidated after a change. */
  engine: ['engine'] as const,
  /** One engine view, as `usePoll` names it (`sources`, `setup_draft`, `ask-setup`…). */
  view: (key: string) => ['engine', key] as const,
  /** One Ask draft's job. */
  askJob: (job: string) => ['engine', 'ask', job] as const,
  /** One text checked by the syntax engine, in its place, at its cursor. */
  syntax: (context: string, text: string, cursor: number) => ['engine', 'syntax', context, text, cursor] as const,
  /** Whether the engine answers (kept by the cache, never fetched). */
  reach: ['reach'] as const,
  /** The installed visualisers' catalogue. */
  visualisers: ['visualisers'] as const,
};
