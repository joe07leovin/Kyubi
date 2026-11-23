// Tag names (step 4): Site › Tags, the naming pattern read from the names the sources sent, with
// this step's band; the step opens it and its Next comes back here at Outputs.
import { useEffect } from 'react';

export function TagsStep() {
  useEffect(() => { window.location.hash = '#/site?tab=tags&from=setup'; }, []);
  return null;
}
