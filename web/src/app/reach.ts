// Whether Kyubi is answering, kept outside React state so a poll's answer re-renders only the
// banner that shows it, not the whole page.
export interface Lost {
  readonly at: number;
  readonly lastAnswer: number | null;
}

export interface Reach {
  readonly answered: (at: number) => void;
  readonly lost: (at: number) => void;
  readonly subscribe: (listener: () => void) => () => void;
  readonly snapshot: () => Lost | null;
}

export function reach(): Reach {
  let lastAnswer: number | null = null;
  let lost: Lost | null = null;
  const listeners = new Set<() => void>();
  const tell = () => {
    for (const listener of listeners) {
      listener();
    }
  };
  return {
    answered: (at) => {
      lastAnswer = at;
      if (lost !== null) {
        lost = null;
        tell();
      }
    },
    lost: (at) => {
      if (lost === null) {
        lost = { at, lastAnswer };
        tell();
      }
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    snapshot: () => lost,
  };
}
