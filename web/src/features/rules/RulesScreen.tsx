// Rules (v27 rules.html, rule-edit.html, rule-history.html, rule-promote.html, ask-rules.html):
// the site's rules at the left; the picked one at the right as it was asked, then When / Only if
// / Do as Kyubi reads it with how each stands now. Change, History and Sites are tabs of the
// picked rule, shown only when the rule has something there. Rules are made and changed by
// asking; every change is reviewed and approved like any other.
import { changeProblem } from '../../app/changeFeedback';
import { tone } from '../../components/State';
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import type { RuleCard, RuleChange, RuleDiffLine, RuleSummary, RuleView } from '../../api/types';
import { useEngineChange, type Outcome } from '../../app/change';
import { useAttention } from '../../app/Faults';
import { useEngine, usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { RuleEditor } from './RuleEditor';
import { useUrlState } from '../../app/url';
import { EmptyState } from '../../components/EmptyState';
import { usePreferences } from '../../components/Preferences';
import { ScreenHeader } from '../../components/ScreenHeader';
import { TabPanel } from '../../components/TabPanel';
import type { Tab } from '../../components/ViewTabs';
import { en } from '../../strings/en';
import { AskDraftReview, useAskDraft } from './AskRule';
import { queryKeys } from '../../api/queryKeys';

const t = en.rules;
type Filter = 'all' | 'firing' | 'running' | 'paused' | 'cross';
type RuleTab = 'now' | 'change' | 'history' | 'sites';
const marks = { firing: 'fault', running: 'ok', paused: 'none', waiting: 'warn', draft: 'none' } as const;
const cardMarks = { met: 'ok', not_met: 'none', done: 'ok', waiting: 'none', alarm: 'fault', idle: 'none' } as const;

const fits = (rule: RuleSummary, filter: Filter) => filter === 'all' || (filter === 'cross' ? rule.cross_site : rule.state === filter);

export function RulesScreen() {
  const [state] = usePoll((client, signal) => client.rules(signal), 'rules');
  const [filter, setFilter] = useUrlState('filter', 'all');
  const asking = useAskDraft();
  const [picked, setPicked] = useUrlState('rule');
  const { setAskOpen } = usePreferences();
  const attention = useAttention();
  const [tab] = useUrlState('tab', 'now');
  // The rule's own action (send, offer) is the primary one while its tab is open.
  // A draft from Ask brings its own primary (send for approval).
  // The rule list leads; the new-rule box opens only from New rule, empty (owner 2026-11-23).
  const [opened, setOpened] = useUrlState('new');
  const editing = asking.draft === null && opened === '1';
  // One primary: the box's Save while it is open, else New rule, while nothing else claims it.
  const free = !attention.visible && tab !== 'change' && tab !== 'sites' && asking.draft === null;
  // The draft shows whether or not the site's rules are listed yet.
  const alone = asking.draft !== null && (state.kind !== 'ready' || state.data.items.length === 0);
  return <>
    <ScreenHeader
      title={t.title}
      actions={<>
        <button type="button" className="btn-2" onClick={() => { setAskOpen(true); }}>{t.newByAsking}</button>
        {editing ? null : <button type="button" className={free ? 'btn' : 'btn-2'} data-primary={free ? true : undefined} onClick={() => { setOpened('1'); }}>{en.checking.newRule}</button>}
      </>}
    />
    {editing ? <RuleEditor primary={free} onClose={() => { setOpened(''); }} /> : null}
    {alone ? <AskDraftReview cards={Cards} /> : state.kind === 'refused' && state.code === 'unsupported' ? null : <Show state={state}>
      {(view) => {
        if (view.items.length === 0) {
          return <EmptyState text={t.none} />;
        }
        const counts = (f: Filter) => view.items.filter((r) => fits(r, f)).length;
        const chosenFilter: Filter = (['all', 'firing', 'running', 'paused', 'cross'] as const).find((f) => f === filter) ?? 'all';
        const shown = view.items.filter((r) => fits(r, chosenFilter));
        const chosen = shown.find((r) => r.id === picked) ?? shown[0] ?? null;
        const filters: Tab<Filter>[] = [
          { id: 'all', label: t.all, count: view.items.length },
          { id: 'firing', label: t.firing, count: counts('firing') },
          { id: 'running', label: t.running, count: counts('running') },
          { id: 'paused', label: t.paused, count: counts('paused') },
          { id: 'cross', label: t.crossSite, count: counts('cross') },
        ];
        return <>
          <TabPanel label={t.filters} tabs={filters.filter((f) => f.id === 'all' || (f.count ?? 0) > 0)} selected={chosenFilter} onSelect={setFilter}>
          <div className="rules-split">
            <ul className="plain rule-list" aria-label={t.list}>
              {shown.map((rule) => (
                <li key={rule.id}>
                  <button type="button" className="rule-row" aria-pressed={chosen?.id === rule.id} onClick={() => { setPicked(rule.id); }}>
                    <strong>{rule.name}</strong>
                    <StateWord rule={rule} />
                    <span className="help">{rule.summary}</span>
                  </button>
                </li>
              ))}
            </ul>
            {asking.draft !== null ? <AskDraftReview cards={Cards} />
              : chosen === null ? null : <Rule key={chosen.id} id={chosen.id} onAsk={() => { setAskOpen(true); }} />}
          </div>
          </TabPanel>
        </>;
      }}
    </Show>}
  </>;
}

function StateWord({ rule }: { readonly rule: RuleSummary }) {
  const { now } = useEngine();
  const since = rule.since_ms === null ? null : en.age.ago(now() - rule.since_ms);
  const word = rule.state === 'waiting' ? t.waitingFor(rule.waiting_for) : t.states[rule.state];
  return <span className="state"><span className={`mark mark-${marks[rule.state]}`} aria-hidden="true" />{t.stateFor(word, since)}</span>;
}

/** One rule in full, with its tabs. */
function Rule({ id, onAsk }: { readonly id: string; readonly onAsk: () => void }) {
  const [state] = usePoll((client, signal) => client.rule(id, signal), `rule:${id}`);
  const [asked, setTab] = useUrlState('tab', 'now');
  const decide = useRuleChange();
  return (
    <section className="rule-detail" aria-label={id}>
      <Show state={state}>
        {(view) => {
          const tabs: Tab<RuleTab>[] = [
            { id: 'now', label: t.tabs.now },
            ...(view.proposed === null ? [] : [{ id: 'change' as const, label: t.tabs.change }]),
            ...(view.versions.length === 0 && view.file === null ? [] : [{ id: 'history' as const, label: t.tabs.history }]),
            ...(view.sites.length <= 1 ? [] : [{ id: 'sites' as const, label: t.tabs.sites }]),
          ];
          const tab: RuleTab = tabs.find((x) => x.id === asked)?.id ?? 'now';
          const draft = view.rule.state === 'draft';
          return <>
            <RuleHead view={view} onAsk={onAsk} decide={decide} />
            {decide.said === null ? null : <p className={decide.said.kind === 'done' ? 'state state-ok' : 'field-problem'} role="status">{decide.said.kind === 'done' ? t.done : changeProblem(decide.said)}</p>}
            {(() => {
              const body = tab === 'change' && view.proposed !== null ? <Change view={view} decide={decide} />
                : tab === 'history' ? <History view={view} decide={decide} />
                : tab === 'sites' ? <Sites view={view} decide={decide} />
                : <Now view={view} decide={decide} />;
              return draft || tabs.length === 1 ? body : <TabPanel label={t.sections} tabs={tabs} selected={tab} onSelect={setTab}>{body}</TabPanel>;
            })()}
          </>;
        }}
      </Show>
    </section>
  );
}

interface Decide {
  readonly busy: boolean;
  readonly said: Outcome | null;
  readonly run: (view: RuleView, change: RuleChange) => void;
}

/** One change to a rule: reviewed on the view it was made on, applied, then every view reloads. */
function useRuleChange(): Decide {
  const { client } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Outcome | null>(null);
  return {
    busy,
    said,
    run: (view, c) => {
      setBusy(true);
      setSaid(null);
      void engineChange(() => client.reviewRule(view.view, view.rule.id, c).then((review) => client.applyRule(review))).then(async (outcome) => {
        await cache.invalidateQueries({ queryKey: queryKeys.engine });
        setBusy(false);
        setSaid(outcome);
      });
    },
  };
}

function RuleHead({ view, onAsk, decide }: { readonly view: RuleView; readonly onAsk: () => void; readonly decide: Decide }) {
  const rule = view.rule;
  const draft = rule.state === 'draft';
  const on = rule.state !== 'paused' && rule.state !== 'waiting';
  // Kyubi holds a waiting rule until its tags exist; it starts on its own, so no switch.
  const held = rule.state === 'waiting';
  return (
    <div className="detail-head rule-head">
      <div>
        <p className="caption">{draft ? t.draftHead : t.head(view.site, t.origins[view.origin], view.version)}</p>
        <h2 className="detail-name">{rule.name}</h2>
      </div>
      <div className="acts">
        {draft ? <>
          <button type="button" className="btn-2" disabled={decide.busy} onClick={() => { decide.run(view, { change: 'discard', version: view.version }); }}>{t.discard}</button>
          <button type="button" className="btn" data-primary disabled={decide.busy} onClick={() => { decide.run(view, { change: 'send', version: view.version }); }}>{t.send}</button>
        </> : <>
          <StateWord rule={rule} />
          <button type="button" className="switch" role="switch" aria-checked={on} aria-label={t.runs(rule.name)} title={held ? t.waitingFor(rule.waiting_for) : on ? t.pause(rule.name) : t.resume(rule.name)} disabled={decide.busy || held} onClick={() => { decide.run(view, { change: on ? 'pause' : 'resume' }); }}><span /></button>
          <button type="button" className="btn-2" onClick={onAsk}>{t.changeByAsking}</button>
        </>}
      </div>
    </div>
  );
}

function Now({ view }: { readonly view: RuleView; readonly decide: Decide }) {
  const { now } = useEngine();
  const back = view.would_have_fired;
  return <>
    {view.asked === null ? null : (
      <blockquote className="asked">
        <p>{view.asked.sentence}</p>
        <footer className="help">{t.asked(view.asked.by, en.at24(view.asked.at_ms, now()), view.rule.state === 'draft' ? null : view.approved_by)}</footer>
      </blockquote>
    )}
    <div className="auto">
      <Cards title={t.when} cards={view.when} />
      {view.only_if.length === 0 ? null : <Cards title={t.onlyIf} cards={view.only_if} />}
      <Cards title={t.then} cards={view.then} />
    </div>
    {[...view.when, ...view.only_if, ...view.then].every((card) => card.now === null) && view.rule.state !== 'firing' ? <p className="help">{t.notRunYet}</p> : null}
    {back === null ? null : <p className="help">{back.at_ms.length === 0 ? t.wouldNever(back.days) : t.wouldHave(back.days, back.at_ms.length, en.list(back.at_ms.map((at) => en.at24(at, now()))))}</p>}
  </>;
}

function Cards({ title, cards }: { readonly title: string; readonly cards: readonly RuleCard[] }) {
  return (
    <section className="rule-block" aria-label={title}>
      <h3 className="caption">{title}</h3>
      <ul className="plain">
        {cards.map((card) => (
          <li key={card.text} className="rule-card" data-state={card.state} {...tone(card.state === 'alarm' ? 'fault' : 'none')}>
            <span className="rule-card-text">{card.text}{card.detail === null ? null : <small>{card.detail}</small>}</span>
            {card.now === null ? null : <span className="rule-card-now"><span className={`mark mark-${cardMarks[card.state]}`} aria-hidden="true" />{card.now}<span className="sr-only">{t.cardStates[card.state]}</span></span>}
          </li>
        ))}
      </ul>
    </section>
  );
}

function Change({ view, decide }: { readonly view: RuleView; readonly decide: Decide }) {
  const proposed = view.proposed;
  if (proposed === null) {
    return null;
  }
  const lines = (title: string, rows: readonly RuleDiffLine[]) => (
    <section className="diff-col" aria-label={title}>
      <h3 className="caption">{title}</h3>
      <ul className="plain">
        {rows.map((line) => (
          <li key={`${line.change}:${line.text}`} className="diff-line" data-change={line.change} {...tone(line.change === 'added' ? 'ok' : line.change === 'changed' ? 'warn' : 'none')}>
            {line.text}
            {line.detail === null && line.was === null ? null : <small>{line.was === null ? null : <span className="was">{t.was(line.was)}</span>}{line.detail}</small>}
          </li>
        ))}
      </ul>
    </section>
  );
  return <>
    <blockquote className="asked"><p>{proposed.asked}</p></blockquote>
    <div className="diff">
      {lines(t.nowVersion(view.version), proposed.before)}
      {lines(t.proposedVersion(proposed.version), proposed.after)}
    </div>
    <div className="step-foot">
      <span className="help">{t.keepsRunning(view.version, proposed.version)}</span>
      <span className="acts">
        <button type="button" className="btn-2" disabled={decide.busy} onClick={() => { decide.run(view, { change: 'discard', version: proposed.version }); }}>{t.discard}</button>
        <button type="button" className="btn" data-primary disabled={decide.busy} onClick={() => { decide.run(view, { change: 'send', version: proposed.version }); }}>{t.send}</button>
      </span>
    </div>
  </>;
}

function History({ view, decide }: { readonly view: RuleView; readonly decide: Decide }) {
  const { now } = useEngine();
  const restorable = view.versions.filter((v) => !v.running && !v.from_git);
  return (
    <div className="rule-history">
      <section aria-label={t.versions}>
        {view.git === null ? null : <p className="rule-git"><span>{t.gitSync(view.git.repo, view.git.branch)}</span><span>{view.git.in_sync ? t.inSync(en.at24(view.git.at_ms, now())) : t.outOfSync}</span></p>}
        <ul className="plain">
          {view.versions.map((v) => (
            <li key={`${String(v.version)}:${v.commit ?? ''}`} className="version-row" aria-current={v.running ? 'true' : undefined}>
              <strong>{v.from_git ? t.fromGit : `v${String(v.version)}`}</strong>
              <span>{v.summary}<small>{v.from_git ? t.waitsInDecisions : t.versionRow(v.asked_by, v.approved_by)}</small></span>
              {v.commit === null ? <span /> : <span className="mono help">{t.commit(v.commit)}</span>}
              <span className="help">{v.from_git ? <a href="#/decisions?filter=rules">{t.review}</a> : v.running ? `${en.at24(v.at_ms, now())} · ${t.runningNow}` : en.at24(v.at_ms, now())}</span>
            </li>
          ))}
        </ul>
        {restorable.length === 0 ? null : (
          <div className="acts">{restorable.slice(0, 1).map((v) => <button key={v.version} type="button" className="btn-2" disabled={decide.busy} onClick={() => { decide.run(view, { change: 'restore', version: v.version }); }}>{t.restore(v.version)}</button>)}</div>
        )}
      </section>
      {view.file === null ? null : (
        <section aria-label={view.file.path}>
          <p className="rule-git"><span>{t.asFile(view.version, view.file.path)}</span></p>
          <pre className="rule-file">{view.file.text}</pre>
        </section>
      )}
    </div>
  );
}

function Sites({ view, decide }: { readonly view: RuleView; readonly decide: Decide }) {
  const offerable = view.sites.filter((s) => !s.this_site && s.fits);
  const [picked, setPicked] = useState<readonly string[]>(offerable.map((s) => s.site));
  return <>
    <p className="help">{t.offerIntro}</p>
    <ul className="plain rule-sites">
      {view.sites.map((s) => (
        <li key={s.site} className="site-fit" data-fits={s.fits}>
          {s.this_site || !s.fits ? <span /> : <input type="checkbox" aria-label={t.pickSite(s.site)} checked={picked.includes(s.site)} onChange={() => { setPicked(picked.includes(s.site) ? picked.filter((x) => x !== s.site) : [...picked, s.site]); }} />}
          <span><strong>{s.site}</strong><small>{s.this_site ? t.thisSite : s.box}</small></span>
          <span>{s.note}</span>
          <span className="help">{s.state}</span>
        </li>
      ))}
    </ul>
    <div className="step-foot">
      <span className="help">{t.offerHint}</span>
      <button type="button" className="btn" data-primary disabled={picked.length === 0 || decide.busy} onClick={() => { decide.run(view, { change: 'offer', sites: picked }); }}>{t.offer(picked.length)}</button>
    </div>
  </>;
}
