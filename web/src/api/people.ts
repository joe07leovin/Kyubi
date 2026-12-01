// The one call a person makes with a reset link or code, before any session exists.
import type { Fetch } from './client';
import { FirstRunRefused, postJson, textField, type Signed } from './firstRun';

export { FirstRunRefused as PeopleRefused };

const defaultFetch: Fetch = (input, init) => fetch(input, init);

/**
 * Spend a reset code: the person's own password is set, the code is used up, their earlier
 * sessions end, and they are signed in. The code and the password travel only in this body.
 */
export async function redeemCode(code: string, password: string, fetcher: Fetch = defaultFetch): Promise<Signed> {
  const value = await postJson(fetcher, '/v1/people/redeem', { code, password }, null);
  return { token: textField(value, 'token'), name: textField(value, 'name') };
}
