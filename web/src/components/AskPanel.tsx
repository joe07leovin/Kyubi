import { en } from '../strings/en';
export function AskPanel({ screen, onClose }: { readonly screen: string; readonly onClose: () => void }) {
  return <aside className="ask-panel" aria-label={en.ask}><header className="panel-head"><h2 className="h3">{en.ask}</h2><button type="button" className="linkish" onClick={onClose}>{en.r2.close}</button></header><div className="panel-body"><p className="help">{en.r2.beside(screen)}</p><p>{en.r2.askMissing}</p><label htmlFor="ask-text">{en.r2.askInput}</label><textarea id="ask-text" disabled /><div className="acts"><button type="button" className="btn-2" disabled>{en.r2.newAsk}</button><button type="button" className="btn" disabled>{en.r2.send}</button></div></div></aside>;
}
