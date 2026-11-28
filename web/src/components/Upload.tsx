// The one upload flow (owner 2026-11-22): every place a document can be added — Model › From
// drawings, a machine's page, the Ask panel, a drop anywhere — uses this part and the one
// endpoint. Kyubi keeps the file, reads it and proposes where it belongs; a person confirms
// the filing with its findings in Model › From drawings.
import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import type { Client } from '../api/client';
import { uploadFiles, type Uploaded } from '../api/upload';
import { en } from '../strings/en';
import { queryKeys } from '../api/queryKeys';

const t = en.documents;

/** The status line for one file's step. */
function said(name: string, outcome: Uploaded | null): string {
  if (outcome === null) {
    return t.uploading(name);
  }
  return outcome.done === null ? t.uploadRefused(name) : t.uploaded(outcome.done.name, outcome.done.known);
}

/** The upload button with its status line; `from` names the place it is on. */
export function Upload({ client, from = null, label = t.upload, help = true }: { readonly client: Client; readonly from?: string | null; readonly label?: string;
  /** False where the button sits in a tool line: only what happened to an upload is said. */
  readonly help?: boolean }) {
  const cache = useQueryClient();
  const input = useRef<HTMLInputElement>(null);
  const [line, setLine] = useState<string | null>(null);
  const take = (files: FileList | null) => {
    if (files === null || files.length === 0) {
      return;
    }
    void uploadFiles(client, Array.from(files), from, (name, outcome) => { setLine(said(name, outcome)); }).then(() => cache.invalidateQueries({ queryKey: queryKeys.engine }));
  };
  return (
    <div className="upload">
      <button type="button" className="btn-2" onClick={() => { input.current?.click(); }}>{label}</button>
      <input ref={input} type="file" multiple className="sr-only" aria-label={label} onChange={(e) => { take(e.target.files); e.target.value = ''; }} />
      {line === null ? (help ? <span className="help">{t.uploadHelp}</span> : null) : <span className="help" role="status">{line}</span>}
    </div>
  );
}

/** Drop files anywhere on what it wraps: they go through the same upload. */
export function DropAnywhere({ client, children }: { readonly client: Client; readonly children: ReactNode }) {
  const cache = useQueryClient();
  const [over, setOver] = useState(false);
  const [line, setLine] = useState<string | null>(null);
  const area = useRef<HTMLDivElement>(null);
  // Listened to natively: a drop target, not a control (the button is the keyboard way).
  useEffect(() => {
    const element = area.current;
    if (element === null) {
      return undefined;
    }
    const carries = (e: DragEvent) => Array.from(e.dataTransfer?.types ?? []).includes('Files');
    // Entering a child leaves its parent: entries and leaves are counted, so the hint goes only
    // when the drag has left the whole area, not when it crosses from one part to another.
    let inside = 0;
    const hold = (e: DragEvent) => { if (carries(e)) { e.preventDefault(); } };
    const enter = (e: DragEvent) => { if (carries(e)) { e.preventDefault(); inside += 1; setOver(true); } };
    const leave = (e: DragEvent) => { if (carries(e)) { inside = Math.max(0, inside - 1); if (inside === 0) { setOver(false); } } };
    const drop = (e: DragEvent) => {
      if (!carries(e)) {
        return;
      }
      e.preventDefault();
      inside = 0;
      setOver(false);
      // Sent from the person's drop (a listener the effect only attaches), never on mount.
      // eslint-disable-next-line no-restricted-syntax
      void uploadFiles(client, Array.from(e.dataTransfer?.files ?? []), null, (name, outcome) => { setLine(said(name, outcome)); }).then(() => cache.invalidateQueries({ queryKey: queryKeys.engine }));
    };
    element.addEventListener('dragenter', enter);
    element.addEventListener('dragover', hold);
    element.addEventListener('dragleave', leave);
    element.addEventListener('drop', drop);
    return () => {
      element.removeEventListener('dragenter', enter);
      element.removeEventListener('dragover', hold);
      element.removeEventListener('dragleave', leave);
      element.removeEventListener('drop', drop);
    };
  }, [client, cache]);
  return (
    <div ref={area} className="drop-anywhere" data-over={over}>
      {children}
      {over ? <p className="drop-hint" aria-hidden="true">{t.dropHere}</p> : null}
      {line === null ? null : <p className="drop-status" role="status">{line} <a href="#/model?tab=drawings">{t.seeFiling}</a></p>}
    </div>
  );
}
