import type { ReactNode } from 'react';
import { en } from '../strings/en';
import { DismissButton } from './DismissButton';
const questions: Readonly<Record<string, readonly string[]>> = en.r3.questions;
/** The Ask panel; a screen that can be asked brings its own part (`children`). */
/** `upload` is the one upload flow's button, given by the app (a shared part imports no feature). */
export function AskPanel({ screen, onClose, children, upload, leaving = false }: { readonly screen: string; readonly onClose: () => void; readonly children?: ReactNode; readonly upload?: ReactNode; readonly leaving?: boolean }) {
  return <aside className={leaving ? 'ask-panel ask-panel-leaving' : 'ask-panel'} aria-label={en.ask} inert={leaving}>
    <header className="ask-header"><div><h2 className="h3">{en.ask}</h2><p className="caption">{en.r2.beside(screen)}</p></div><button type="button" className="linkish" disabled>{en.r2.newAsk}</button><DismissButton label={en.r3.closeAsk} onClick={onClose} /></header>
    {children !== undefined ? children : <><div className="ask-body"><p>{en.r2.askMissing}</p><p>{en.r3.askIntro}</p><div className="ask-suggestions">{(questions[screen] ?? en.r3.generalQuestions).map((question) => <button type="button" key={question} className="btn-2" disabled>{question}</button>)}</div>{upload}</div>
    <form className="ask-input" onSubmit={(event) => { event.preventDefault(); }}><label htmlFor="ask-text" className="sr-only">{en.r2.askInput}</label><input className="input" id="ask-text" disabled placeholder={en.r2.askInput} /><button type="submit" className="btn-2" disabled>{en.r2.send}</button></form></>}
  </aside>;
}
