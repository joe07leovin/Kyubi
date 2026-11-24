// Names checked while you type (owner-approved docs/designs/name-checking.html): the text with
// each name underlined by what the syntax engine found (red: not in this site or not a valid
// name, amber: a valid new name kept as a placeholder, blue: style or units), the findings
// under it with their fix, and the site's real names offered for the word at the cursor
// (Enter or Tab takes one). The engine checks; this part only draws and edits the text.
import { useQuery } from '@tanstack/react-query';
import { useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import type { SyntaxContext, SyntaxDiagnostic, SyntaxSeverity, SyntaxView } from '../api/types';
import { queryKeys } from '../api/queryKeys';
import { useEngine } from './engine';
import { byteOfIndex, indexOfByte } from '../lib/bytes';
import { en } from '../strings/en';
import { tone, type StateTone } from '../components/State';
import { after } from '../lib/timers';

const t = en.checking;
/** Typing settles this long before the engine is asked. */
const SETTLE_MS = 150;
/** The word being typed is judged only after a pause this long (or once the cursor leaves it). */
const PAUSE_MS = 900;
/** The box shows at least this many lines and grows with its text. */
const MIN_ROWS = 3;
const TONES: Readonly<Record<SyntaxSeverity, StateTone>> = { error: 'fault', warning: 'warn', info: 'selected' };
/** A character of a word the engine reads as one (a tag, a path, a unit). */
const WORD = /[\p{L}\p{N}\-_/.%°³²]/u;

export interface Checked {
  /** Red findings: a save waits for them. */
  readonly errors: number;
  /** Amber and blue findings: notes, never blocking. */
  readonly notes: number;
}

/** The word at the cursor: where it starts and what it is. */
function wordAt(text: string, cursor: number): { readonly start: number; readonly word: string } {
  let start = cursor;
  while (start > 0 && WORD.test(text.charAt(start - 1))) { start -= 1; }
  return { start, word: text.slice(start, cursor) };
}

function useSettled<T>(value: T): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    return after(SETTLE_MS, () => { setSettled(value); });
  }, [value]);
  return settled;
}

/** The engine's reading of `text` in `context`, with suggestions at `cursor`. */
function useSyntax(text: string, context: SyntaxContext, cursor: number): SyntaxView | null {
  const { client } = useEngine();
  const asked = useSettled({ text, cursor });
  const query = useQuery<SyntaxView>({
    queryKey: queryKeys.syntax(context, asked.text, asked.cursor),
    enabled: asked.text.trim() !== '',
    retry: false,
    refetchOnWindowFocus: false,
    placeholderData: (previous) => previous,
    queryFn: ({ signal }) => client.syntaxCheck(asked.text, context, byteOfIndex(asked.text, asked.cursor), signal),
  });
  // An answer for another text would mark the wrong words: only this text's answer is shown.
  return text.trim() === '' || asked.text !== text || query.isPlaceholderData ? null : (query.data ?? null);
}

/** The text with each finding's span marked, for the layer under the input. */
function marked(text: string, findings: readonly SyntaxDiagnostic[]): ReactNode[] {
  const spans = [...findings]
    .map((d) => ({ d, start: indexOfByte(text, d.start), end: indexOfByte(text, d.end) }))
    .filter((s) => s.end > s.start)
    .sort((a, b) => a.start - b.start);
  const out: ReactNode[] = [];
  let at = 0;
  for (const s of spans) {
    if (s.start < at) { continue; }
    out.push(text.slice(at, s.start));
    out.push(<span key={`${String(s.start)}-${s.d.severity}`} className="mark-line" data-severity={s.d.severity}>{text.slice(s.start, s.end)}</span>);
    at = s.end;
  }
  out.push(`${text.slice(at)}\n`);
  return out;
}

export function CheckedText({ id, label, value, onChange, context, placeholder, rows = MIN_ROWS, onChecked, onEnter, hideLabel = false }: {
  readonly id: string;
  readonly label: string;
  readonly value: string;
  readonly onChange: (value: string) => void;
  readonly context: SyntaxContext;
  readonly placeholder?: string;
  readonly rows?: number;
  readonly onChecked?: (checked: Checked) => void;
  /** Enter without Shift, when no name is offered: send the text (Shift+Enter starts a new line). */
  readonly onEnter?: () => void;
  readonly hideLabel?: boolean;
}) {
  const input = useRef<HTMLTextAreaElement>(null);
  const layer = useRef<HTMLDivElement>(null);
  const menuId = useId();
  const [cursor, setCursor] = useState(value.length);
  const [focused, setFocused] = useState(false);
  const [active, setActive] = useState(0);
  const [closed, setClosed] = useState(false);
  const [kept, setKept] = useState<ReadonlySet<string>>(new Set());
  const view = useSyntax(value, context, cursor);
  // While a word is being typed it is not judged yet: no line under half a name.
  const [typing, setTyping] = useState(false);
  useEffect(() => (typing ? after(PAUSE_MS, () => { setTyping(false); }) : undefined), [typing, value]);
  const atCursor = (d: SyntaxDiagnostic) => indexOfByte(value, d.start) <= cursor && indexOfByte(value, d.end) >= cursor;
  const findings = (view?.diagnostics ?? []).filter((d) => !(typing && atCursor(d)));
  // A name typed in another case is the name: once its word is done it is written as the site writes it.
  useEffect(() => {
    if (view === null || typing) { return; }
    const recased = view.tokens.find((tk) => {
      const from = indexOfByte(value, tk.start), to = indexOfByte(value, tk.end);
      const said = value.slice(from, to);
      return said !== tk.text && said.toUpperCase() === tk.text.toUpperCase() && !(from <= cursor && to >= cursor);
    });
    if (recased !== undefined) {
      const from = indexOfByte(value, recased.start), to = indexOfByte(value, recased.end);
      onChange(`${value.slice(0, from)}${recased.text}${value.slice(to)}`);
    }
  }, [view, typing, value, cursor, onChange]);
  // The box grows with its text, from its first lines.
  useLayoutEffect(() => {
    const box = input.current;
    if (box === null) { return; }
    box.style.height = 'auto';
    box.style.height = `${String(box.scrollHeight)}px`;
  }, [value]);
  const errors = findings.filter((d) => d.severity === 'error').length;
  const notes = findings.length - errors;
  useEffect(() => { onChecked?.({ errors, notes }); }, [errors, notes, onChecked]);
  const { start, word } = wordAt(value, cursor);
  const offered = focused && !closed && word !== '' ? (view?.suggestions ?? []).filter((s) => s.offer === 'name') : [];
  const shown = Math.min(active, Math.max(offered.length - 1, 0));
  const edit = (next: string, at: number) => {
    onChange(next);
    setCursor(at);
    setClosed(false);
    window.requestAnimationFrame(() => { input.current?.setSelectionRange(at, at); });
  };
  const take = (name: string) => {
    const next = `${value.slice(0, start)}${name} ${value.slice(cursor)}`;
    edit(next, start + name.length + 1);
    input.current?.focus();
  };
  const fix = (d: SyntaxDiagnostic, to: string) => {
    const from = indexOfByte(value, d.start);
    const end = indexOfByte(value, d.end);
    edit(`${value.slice(0, from)}${to}${value.slice(end)}`, from + to.length);
  };
  const keys = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (offered.length === 0) {
      if (event.key === 'Enter' && !event.shiftKey && onEnter !== undefined) { event.preventDefault(); onEnter(); }
      return;
    }
    if (event.key === 'ArrowDown') { event.preventDefault(); setActive((shown + 1) % offered.length); }
    else if (event.key === 'ArrowUp') { event.preventDefault(); setActive((shown - 1 + offered.length) % offered.length); }
    else if (event.key === 'Enter' || event.key === 'Tab') { event.preventDefault(); const pick = offered[shown]; if (pick !== undefined) { take(pick.insert); } }
    else if (event.key === 'Escape') { event.preventDefault(); setClosed(true); }
  };
  const moved = () => { setCursor(input.current?.selectionStart ?? value.length); };
  return (
    <div className="checked-text">
      <label htmlFor={id} className={hideLabel ? 'sr-only' : 'caption'}>{label}</label>
      <div className="checked-box">
        <div ref={layer} className="checked-layer input" aria-hidden="true">{marked(value, findings)}</div>
        <textarea
          ref={input}
          id={id}
          className="input checked-input"
          rows={rows}
          value={value}
          placeholder={placeholder}
          spellCheck={false}
          role="combobox"
          aria-expanded={offered.length > 0}
          aria-controls={menuId}
          aria-autocomplete="list"
          aria-activedescendant={offered.length > 0 ? `${menuId}-${String(shown)}` : undefined}
          onChange={(e) => { onChange(e.target.value); setCursor(e.target.selectionStart); setActive(0); setClosed(false); setTyping(true); }}
          onKeyDown={keys}
          onKeyUp={(e) => { if (e.key === 'ArrowLeft' || e.key === 'ArrowRight' || e.key === 'Home' || e.key === 'End') { moved(); } }}
          onClick={moved}
          onFocus={() => { setFocused(true); }}
          onBlur={() => { setFocused(false); }}
          onScroll={(e) => { if (layer.current !== null) { layer.current.scrollTop = e.currentTarget.scrollTop; } }}
        />
        <div id={menuId} role="listbox" aria-label={t.suggestions} className="checked-menu" hidden={offered.length === 0}>
          <p className="caption">{t.menu(offered.length + (view?.not_shown ?? 0))}</p>
          {offered.map((s, i) => (
            <div
              key={s.insert}
              id={`${menuId}-${String(i)}`}
              role="option"
              tabIndex={-1}
              aria-selected={i === shown}
              {...tone(i === shown ? 'selected' : null)}
              className="checked-option"
              onMouseDown={(e) => { e.preventDefault(); take(s.insert); }}
            >
              <span className="mono">{s.insert}</span>
              <span className="help">{s.label}</span>
            </div>
          ))}
        </div>
      </div>
      {value.trim() === '' ? null : (
        <ul className="plain checked-findings" aria-label={t.problems} aria-live="polite">
          {findings.length === 0 && view !== null ? <li {...tone('ok')}>{t.allFound}</li> : null}
          {findings.map((d) => {
            const said = value.slice(indexOfByte(value, d.start), indexOfByte(value, d.end));
            return (
              <li key={`${String(d.start)}-${d.severity}`} {...tone(TONES[d.severity])}>
                <span className="sr-only">{t.said(t.severity[d.severity])}</span>
                <span className="mono">{said}</span>
                <span>{d.message}</span>
                {d.fix !== null ? (
                  <button type="button" className="linkish" onClick={() => { fix(d, d.fix ?? said); }}>{t.use(d.fix)}</button>
                ) : d.severity === 'warning' ? (
                  kept.has(said) ? <span className="help">{t.kept(said)}</span> : <button type="button" className="linkish" onClick={() => { setKept(new Set([...kept, said])); }}>{t.keep}</button>
                ) : null}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
