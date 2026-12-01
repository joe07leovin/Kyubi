// The one call a person makes with a reset link or code, before any session exists.
import type { Fetch } from './client';
import { count, FirstRunRefused, postJson, read, textField, type Signed } from './firstRun';

export { FirstRunRefused as PeopleRefused };

const defaultFetch: Fetch = (input, init) => fetch(input, init);

/** The shortest password the box takes, in characters (`password_chars` of its people
 * settings); null when not told (then the box alone checks it). */
export async function passwordChars(fetcher: Fetch = defaultFetch): Promise<number | null> {
  return count(await read(fetcher, '/v1/people/rules'), 'password_chars');
}

/**
 * Spend a reset code: the person's own password is set, the code is used up, their earlier
 * sessions end, and they are signed in. The code and the password travel only in this body.
 */
export async function redeemCode(code: string, password: string, fetcher: Fetch = defaultFetch): Promise<Signed> {
  const value = await postJson(fetcher, '/v1/people/redeem', { code, password }, null);
  return { token: textField(value, 'token'), name: textField(value, 'name') };
}
