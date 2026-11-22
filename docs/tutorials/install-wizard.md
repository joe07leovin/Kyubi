# Installing Kyubi: one question, then the browser

Installing Kyubi is like having a new alarm system fitted. The fitter asks one thing: what the
box is for. Then you set the code yourself at the panel, and you are handed a spare key to keep
somewhere safe. Kyubi's installer asks only the box's role (edge collector, edge with screens,
central, everything). If the role has screens, everything else happens in one browser page that
looks the same on Windows, macOS and Linux:

1. make the first admin, using the one-time code the installer printed;
2. save the recovery key, shown once;
3. go on to set up your first site.

## Try it from the checkout

This runs the same steps an installer runs, on this computer, with no plant and no package.
Build the web app and then the program (the program carries the web app inside it):

```
cd web && npm ci && npm run build && cd ..
cargo build -p kyubi-bin
```

Make an empty box: a settings file and a state folder of its own.

```
mkdir -p try-box
printf '[edge]\nid = "box-a"\nstate_dir = "try-box/state"\n' > try-box/kyubi.toml
```

(In PowerShell: `Set-Content try-box/kyubi.toml "[edge]`nid = `"box-a`"`nstate_dir = `"try-box/state`""`.)

Prepare the browser set-up, as an installer does for a role with screens:

```
target/debug/kyubi --config try-box/kyubi.toml first-run start
```

Expect (your code differs):

```
Front door settings written: try-box/front-door.toml
Finish set-up in a browser on this computer:
  http://127.0.0.1:9470/#/first-run
One-time code: 2222-3477
```

Start Kyubi. The box has no source yet, so it serves only the web page until one is set up:

```
target/debug/kyubi --config try-box/kyubi.toml run
```

Expect:

```
No sources yet: serving only the roles' services until one is set up.
Web front door: http://127.0.0.1:9470/
```

Open http://127.0.0.1:9470/#/first-run in a browser.

Every step has Kyubi's logo, the fox, and its name at the top. While Next is closed, the line beside it says
what is still missing ("Still needs the one-time code, your name, ...").

1. **1 of 3 · Make the first admin.** Type the one-time code, your name and a password of at
   least 12 characters. Next.
2. **2 of 3 · Save your recovery key.** A key like `ZCQT-Z163-8JB7-D9N1-7M8Z` is shown. Print
   the set-up sheet or save it as a file. Tick "I have stored it somewhere safe, away from this
   box" (Next stays closed until you do). Next.
3. **3 of 3 · Set up your first site.** Pick where to start:
   - **Found on your network** (picked first): lists what the set-up form has found so far, for
     each source the points its browse found ("press-1 · 12 points"). On a new box it says
     "Nothing found yet": searching the network for devices is not in this version.
   - **Ask Kyubi to help**: the set-up form opens with the Ask panel beside it.
   - **Start from a template**: shown as not in this version.

   "Set up a site" opens the set-up form for the start you picked; "Later" opens Kyubi.

Open http://127.0.0.1:9470/ in a new tab: it now asks for your name and password ("Sign in to
Kyubi"). Stop Kyubi with Ctrl+C. Delete the `try-box` folder when you are done.

## With the installers

- **Windows:** run Kyubi-Setup.exe. Pages: welcome, the box's role, install, finish. For a role
  with screens, the finish page shows the one-time code and offers "Open Kyubi". Without
  questions: `Kyubi-Setup.exe /S /ROLE=edge-screen`.
- **macOS:** open Kyubi.dmg and run Kyubi.pkg. The role is a choice on the Customize page. For a
  role with screens, the browser opens on the set-up and the installer log shows the code. For
  IT: `sudo installer -pkg Kyubi.pkg -target / -applyChoiceChangesXML choices.xml`.
- **Linux (Debian, Ubuntu, Raspberry Pi; the same on .rpm systems):**
  `sudo apt install ./kyubi_<version>_<arch>.deb` asks the role as a numbered list. For a role
  with screens it prints the address and the one-time code. Without questions:
  `sudo KYUBI_ROLE=edge apt install -y ./kyubi.deb`. On a box with no browser, open an SSH tunnel
  from your PC (`ssh -L 9470:127.0.0.1:9470 <box>`) and open the address there.

Removing Kyubi keeps the data on every system. Windows asks "also delete my data" (no by
default). `apt remove` and `dnf remove` keep it. On macOS, `sudo /Library/Kyubi/uninstall.sh`
keeps it unless you add `--delete-data`.

## When it goes wrong

- **A wrong code:** "That code is not right. Check the code the installer printed." After 5
  wrong tries: "Too many wrong tries. Wait 10 minutes, or make a new code with kyubi first-run
  start."
- **A code older than a day:** "That code is older than a day. Make a new one with kyubi
  first-run start."
- **A password under 12 characters:** "At least 12 characters." shows under the field, and Next
  stays closed.
- **The browser closed after step 1:** opening the address again asks you to sign in. Then step 2
  shows a new recovery key, and the old one stops working.
- **After set-up:** `kyubi first-run start` answers "set-up is finished". The set-up page cannot
  run again; every one of its addresses answers 410.
- **An unknown role:** `KYUBI_ROLE=huge` or `/ROLE=huge` is refused with the list of roles, and
  nothing is installed.
- **No terminal and no KYUBI_ROLE:** the box is installed as an edge collector, and the installer
  says so.
