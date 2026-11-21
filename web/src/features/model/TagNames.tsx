import { ScreenHeader } from '../../components/ScreenHeader';
import { en } from '../../strings/en';
import { Naming, useUnsure } from '../../app/Naming';
import { NameGroups } from './NameGroups';

/** The set-up Form's Tag names step as a page of its own: the same table the Model screen
 * mounts. Close keeps the work: every answer is already recorded when it is confirmed. */
export function TagNames() {
  const naming = useUnsure();
  return <>
    <ScreenHeader title={en.model.tagNames} sub={en.model.tagNamesSub} actions={<a className="btn-2" href="#/">{en.r2.close}</a>} />
    <NameGroups />
    <Naming {...naming} />
  </>;
}
