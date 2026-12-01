# Reset a password you lost

A lost password at the plant is like a lost key to the site office: you do not ask the office to
read your mind, you ask the person with the master key to cut you a new one, once, and you set
your own lock afterwards. Here the master key is being root (or an Administrator) on the Kyubi box.
Kyubi never shows or sends a password: the box gives you a one-time link, and you choose the
password yourself, in your own browser.

## Try it

On the Kyubi box, as root (macOS and Linux: put `sudo` in front; Windows: an Administrator
prompt, "Run as administrator").

1. See who can sign in.

   ```sh
   sudo kyubi people list
   ```

   You see one line per person, for example:

   ```text
   Name                     Role         Enabled   Password  Passkeys  Last sign-in
   Ana Silva                operator     yes       set       0         -
   ```

2. Make a new link for Ana.

   ```sh
   sudo kyubi people reset "Ana Silva"
   ```

   You see the link, once. It is not printed anywhere else and it is not in any log:

   ```text
   Reset for Ana Silva. Open this link on the person's own computer, once, before 15:42 UTC:
     https://kyubi.plant.example/#/set-password/K7QF-2M9X-TR4C-8HJW
   Or open https://kyubi.plant.example/#/set-password and type: K7QF-2M9X-TR4C-8HJW
   Sealed as access record 48213.
   ```

   With no site name yet, the link starts `http://127.0.0.1:9470/`.

3. Open the link in Ana's browser. The page is called **Set your password** and has one
   field. The code disappears from the address bar as the page opens. Type a password of at least
   12 characters and press **Set password**; **Show** lets you see what you typed. The least
   length is `password_chars` in `people.toml`, and the page says this box's own number. Kyubi
   signs Ana in and opens Home. Any browser Ana was signed in on before is signed out.

4. Try the link again. It says the link was used and to ask for a new one. A link also stops
   after one hour, or when you make a newer one for the same person, or when you disable them.

5. Stop and start without the service. Stop Kyubi (`sudo systemctl stop kyubi`,
   `sudo launchctl bootout system/io.kyubi.kyubi`, or stop the service on Windows), run the same
   reset again, and start Kyubi. It works while the service is stopped too: the command opens the
   store itself, seals the record, and hands every file it made back to the service's own account,
   so Kyubi starts and signs Ana in as before. It never follows a link while it does this: a
   link, or anything that is not a plain file or folder, in the state folder or the access log
   is refused and named, and the change is not done.

6. Switch a person off and on:

   ```sh
   sudo kyubi people disable "Ana Silva"
   sudo kyubi people enable "Ana Silva"
   ```

   Disabled: no sign-in, sessions ended, links ended. Enabled: the password is as it was.

## When it goes wrong

- *"only root or an elevated Administrator may do that"*: run the command with `sudo`, or from an
  Administrator prompt.
- *"the local channel is not the service's: ..."*: something other than Kyubi's own service
  answered where the service should be. Nothing was sent to it. Do not go on; ask who installed
  what on this box.
- *"the service is running and holds the people store"* does not appear: when the service runs,
  the command talks to it; it never writes the files behind its back.
- *"nothing was changed: ... is a link"*: something other than Kyubi put a link (or a pipe, or a
  second name for a file) in the state folder or the access log. Remove it, ask who made it,
  and run the same command again.
- *"the change was not made: ... password sign-in will be held when Kyubi next starts"*: the
  same, found after the record was sealed. Remove the entry it names and run the same command
  again before you start Kyubi; that seals the store again and lifts the hold.
- *"the people file changed outside Kyubi"* on the list: someone edited `people.json` by hand or
  restored an old copy. Password sign-in is on hold until you run `reset`, `enable` or `disable`
  on the box, which seals the file again (as its own record).
- On the page: "This link has expired", "This link was used already" and "Too many tries from
  this computer just now" each say what happened; the last one clears after a minute. Ask for a
  new link, or wait.
- A link opened by someone else is the same as a link forwarded: whoever opens it first sets the
  password. Send it only to the person, and use `kyubi people list` after to see that a password is
  set.

Where the limits come from: `people.toml` beside the configuration (see docs/runtime-settings.md).
