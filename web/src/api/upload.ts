// The one upload flow's call: a file's bytes as base64 to /v1/documents/upload.
import type { Client } from './client';
import type { DocumentUploaded } from './types';

/** Bytes turned into base64 at a time: a multiple of 3 under the 32 Ki call-argument limit. */
const CHUNK = 32766;

/** A file's bytes as base64, for the upload body. */
export async function base64(file: Blob): Promise<string> {
  const bytes = new Uint8Array(await file.arrayBuffer());
  let text = '';
  for (let at = 0; at < bytes.length; at += CHUNK) {
    text += String.fromCharCode(...bytes.subarray(at, at + CHUNK));
  }
  return btoa(text);
}

/** One file's outcome: kept (or already kept), or refused. */
export interface Uploaded { readonly name: string; readonly done: DocumentUploaded | null }

/** Upload files one after another, saying each one as it starts and ends. */
export async function uploadFiles(client: Client, files: readonly File[], from: string | null, each: (name: string, outcome: Uploaded | null) => void): Promise<void> {
  for (const file of files) {
    each(file.name, null);
    try {
      const done = await client.uploadDocument({ name: file.name, kind: null, from, content: await base64(file) });
      each(file.name, { name: done.name, done });
    } catch {
      each(file.name, { name: file.name, done: null });
    }
  }
}
