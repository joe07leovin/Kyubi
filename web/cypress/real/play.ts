// Plays the real-engine walk (walk.json) in Cypress; tools/e2e-real/playwright.mjs plays the same
// steps. Values starting with $ come from the world tools/e2e-real/launch.mjs made. Only EXAMPLE
// names, never plant data. Actions:
//   ['visit', path]  ['label', text, value]  ['fill', selector, value]  ['select', selector, option]
//   ['upload', selector, file]  ['tick', label]  ['press', exact text]  ['pressAt', selector]
//   ['see', text, seconds?]  ['gone', selector]  ['delivered', seconds] (the local webhook got a record)
//   ['typed', point, seconds?] (the webhook got a value and a time for this point)
import walk from './walk.json';

export type Action = readonly (string | number)[];
export interface Step { readonly say: string; readonly act: readonly Action[]; readonly pending?: string }
export interface World { readonly url: string; readonly code: string; readonly ca: string; readonly broker: { readonly port: number; readonly user: string; readonly password: string }; readonly webhook: { readonly url: string } }
export const WALK: readonly Step[] = walk;

/** A value from the walk, with $names taken from the world. */
export function value(v: string | number | undefined, world: World): string {
  const text = String(v);
  if (!text.startsWith('$')) { return text; }
  const named = new Map<string, string>([['$code', world.code], ['$port', String(world.broker.port)], ['$ca', world.ca], ['$user', world.broker.user], ['$password', world.broker.password], ['$webhook', world.webhook.url]]);
  const found = named.get(text);
  if (found === undefined) { throw new Error(`the walk names ${text}, which the world does not have`); }
  return found;
}

const exact = (text: string) => new RegExp(`^\\s*${text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\s*$`);

export function act(world: World, action: Action): void {
  const [kind, a, b]: readonly (string | number | undefined)[] = action;
  const first = String(a);
  switch (kind) {
    case 'visit': cy.visit(first); return;
    case 'label':
      cy.contains('label', exact(first)).invoke('attr', 'for').then((id) => {
        cy.get(`#${String(id)}`).clear().type(value(b, world), { log: !first.toLowerCase().includes('password') });
      });
      return;
    case 'fill': cy.get(first).clear().type(value(b, world), { log: !first.includes('password') }); return;
    case 'select': cy.get(first).select(String(b)); return;
    case 'upload': cy.get(first).selectFile(value(b, world), { force: true }); return;
    case 'tick':
      cy.get('body').then((body) => {
        const boxed = body.find(`input[aria-label="${first}"]`);
        if (boxed.length > 0) { cy.get(`input[aria-label="${first}"]`).check(); } else { cy.contains('label', first).click(); }
      });
      return;
    case 'press':
      cy.get('body').then((body) => {
        const pressable = body.find('button, a').filter((_, e) => exact(first).test(e.textContent));
        if (pressable.length > 0) { cy.contains('button, a', exact(first)).click(); } else { cy.contains(exact(first)).click(); }
      });
      return;
    case 'pressAt': cy.get(first).first().click(); return;
    case 'see': cy.contains(first, { timeout: (action.length > 2 ? Number(b) : 20) * 1000 }).should('be.visible'); return;
    case 'delivered': {
      const deadline = Date.now() + Number(a) * 1000;
      const wait = (): void => {
        cy.task<number>('webhookBodies').then((count) => {
          if (count > 0) { return; }
          if (Date.now() > deadline) { throw new Error('the webhook received no record'); }
          cy.wait(500);
          wait();
        });
      };
      wait();
      return;
    }
    case 'typed': {
      const deadline = Date.now() + (action.length > 2 ? Number(b) : 60) * 1000;
      const wait = (): void => {
        cy.task<string | null>('webhookTyped', first).then((missing) => {
          if (missing === null) { return; }
          if (Date.now() > deadline) { throw new Error(missing); }
          cy.wait(1000);
          wait();
        });
      };
      wait();
      return;
    }
    case 'gone': cy.get(first, { timeout: 20000 }).should('not.exist'); return;
    default: throw new Error(`unknown walk action ${String(kind)}`);
  }
}
