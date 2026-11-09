import { useEffect, useState } from "react";
// Origin-private process memory only: never cookies, URLs or browser storage.
let sessionProof: string | undefined;
export function setSessionProof(proof: string) {
  sessionProof = proof;
}
export class ApiError extends Error {
  constructor(
    message: string,
    public status: number,
  ) {
    super(message);
  }
}
export async function request<T>(
  operation: string,
  arguments_: unknown = {},
  signal?: AbortSignal,
): Promise<T> {
  const response = await fetch("/api/v1/workspace", {
    method: "POST",
    credentials: "same-origin",
    headers: {
      "Content-Type": "application/json",
      "X-Kyubi-Request": "local",
      "X-Kyubi-Proof": sessionProof || "",
    },
    body: JSON.stringify({ operation, arguments: arguments_ }),
    signal,
  });
  const result = await response
    .json()
    .catch(() => ({
      error: `Request rejected (${response.status}). Narrow the result or check the configured response budget.`,
    }));
  if (!response.ok)
    throw new ApiError(
      result.error || "The operation could not be completed.",
      response.status,
    );
  return result.data as T;
}
export function useResource<T>(operation: string, args: unknown, refresh = 0) {
  const [data, setData] = useState<T>();
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  const [attempt, setAttempt] = useState(0);
  const key = JSON.stringify(args);
  useEffect(() => {
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    setLoading(true);
    setError("");
    async function load() {
      try {
        const next = await request<T>(
          operation,
          JSON.parse(key),
          controller.signal,
        );
        if (!controller.signal.aborted) {
          setData(next);
          setError("");
        }
      } catch (error) {
        if (!controller.signal.aborted) {
          setData(undefined);
          setError(error instanceof Error ? error.message : "Read unavailable");
        }
      } finally {
        if (!controller.signal.aborted) {
          setLoading(false);
          if (refresh) timer = setTimeout(load, refresh);
        }
      }
    }
    void load();
    return () => {
      controller.abort();
      if (timer) clearTimeout(timer);
    };
  }, [operation, key, refresh, attempt]);
  return { data, error, loading, reload: () => setAttempt((n) => n + 1) };
}
export function useDebounced(value: string, delay: number) {
  const [debounced, set] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => set(value), delay);
    return () => clearTimeout(timer);
  }, [value, delay]);
  return debounced;
}
export const identity = (value: { source: string; address: string }) =>
  JSON.stringify([value.source, value.address]);
