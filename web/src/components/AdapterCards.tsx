import { Truncate } from './Truncate';
import { AdapterIcon } from './AdapterIcon';
import { Icon } from './Icon';

export interface AdapterCard {
  readonly id: string;
  readonly title: string;
  /** Version and installed state, one line. */
  readonly version: string;
  readonly description: string;
  readonly icon?: readonly string[] | null | undefined;
  /** Short words the package declares about itself (Plant, Poll, MQTT). */
  readonly tags?: readonly string[] | undefined;
}

/**
 * Adapters listed like packages in a package manager: the package's own icon, name, version and
 * installed state on one line, what it does, its tags; all from the package manifest. Picking
 * one marks it; there is one marked at most, unless `chosen` is given (then each one picked is
 * ticked on or off, any number).
 */
export function AdapterCards({ label, cards, selected, chosen, onPick }: {
  readonly label: string;
  readonly cards: readonly AdapterCard[];
  readonly selected: string | null;
  readonly chosen?: ReadonlySet<string> | undefined;
  readonly onPick: (id: string) => void;
}) {
  return (
    <ul className="pkgs" aria-label={label}>
      {cards.map((card) => (
        <li key={card.id}>
          <button type="button" className="pkg" aria-pressed={chosen === undefined ? selected === card.id : chosen.has(card.id)} onClick={() => { onPick(card.id); }}>
            {chosen === undefined ? null : <span className="tick" data-on={chosen.has(card.id)} aria-hidden="true">{chosen.has(card.id) ? <Icon name="check" /> : null}</span>}
            <span className="pkg-icon"><AdapterIcon paths={card.icon} /></span>
            <span className="pkg-top"><span className="pkg-title"><CardText text={card.title} /></span><small>{card.version}</small></span>
            <span className="pkg-text"><CardText text={card.description} /></span>
            {card.tags === undefined || card.tags.length === 0 ? null : <span className="pkg-tags">{card.tags.map((tag) => <span key={tag}>{tag}</span>)}</span>}
          </button>
        </li>
      ))}
    </ul>
  );
}

function CardText({ text }: { readonly text: string }) {
  return /\s/u.test(text.trim()) ? text : <Truncate text={text} />;
}
