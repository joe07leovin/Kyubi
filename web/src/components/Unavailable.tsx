import { en } from '../strings/en';
/** A reserved region, never a made-up measurement or an enabled-looking action. */
export function Unavailable() {
  return <p className="empty">{en.unavailable}</p>;
}
