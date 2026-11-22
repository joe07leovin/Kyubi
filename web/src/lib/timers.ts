// The one module that starts timers (a lint rule keeps setTimeout and setInterval here): every
// wait is abortable, so a closed screen leaves nothing running.

/** Resolves after `ms`, or rejects at once when `signal` aborts. */
export function sleep(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise<void>((resolve, reject) => {
    const stopped = () => new Error('stopped');
    if (signal.aborted) { reject(stopped()); return; }
    const stop = () => { window.clearTimeout(timer); reject(stopped()); };
    const timer = window.setTimeout(() => { signal.removeEventListener('abort', stop); resolve(); }, ms);
    signal.addEventListener('abort', stop, { once: true });
  });
}

/** Calls `then` after `ms`; the returned function cancels it. */
export function after(ms: number, then: () => void): () => void {
  const timer = window.setTimeout(then, ms);
  return () => { window.clearTimeout(timer); };
}

/** Calls `then` every `ms`; the returned function stops it. */
export function every(ms: number, then: () => void): () => void {
  const timer = window.setInterval(then, ms);
  return () => { window.clearInterval(timer); };
}
