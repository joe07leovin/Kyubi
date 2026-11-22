// The words the shipped visualisers show. A visualiser package brings its own words.
export const words = {
  waiting: 'Waiting for readings…',
  addSignal: 'Add a signal to see its trend.',
  noReadings: 'No readings of these signals yet.',
  gap: (cause: string) => `gap: ${cause}`,
  range: (min: string, max: string, at: string) => `${min} to ${max} · ${at}`,
  columns: { signal: 'Signal', value: 'Value', age: 'Age' },
  sortedUp: ' ↓',
  sortedDown: ' ↑',
  table: 'Latest readings of the chosen signals',
  chart: (signals: string, from: string, to: string) => `${signals} from ${from} to ${to}`,
} as const;
