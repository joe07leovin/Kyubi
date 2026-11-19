# Set up a site from the screen: the name

Like filling in a paper form at a counter that the clerk keeps for you: you write the first
line, hand it over, and the form stays at the counter until you sign it. Kyubi keeps the set-up
of a new site the same way, one step at a time. Nothing runs until the last step is signed.
This page covers the first step, the site's name. The other five steps show their place and say
"Not available in this version." for now.

## Try it

Start from the first slice tutorial (docs/tutorials/first-slice.md): its steps 1 to 4 build
Kyubi, start the memory simulator, prepare `$HOME/kyubi-first-slice` and start Kyubi with your
token. Then open http://127.0.0.1:9470/ and log in.

| Click | What you see |
| --- | --- |
| **New site** at the top right of **All sites** | **Set up a new site**, with **Ask** / **Form** at the right and **Form** selected. Six numbered steps: **1 Name** is open; 2 to 6 say "After name", "After schema" and so on. At the right, **The new site so far** marks Name as **Now** with "Next: type the site’s name", and shows "Kyubi on first-slice". **Continue to schema** is greyed out. Under the field: "Nothing kept yet. Kyubi keeps each step when you continue; nothing runs until you sign." |
| Type `Cork packaging` in **Site name** | The title becomes **Set up Cork packaging** as you type. |
| Press **Enter** (or **Continue to schema**) | Step 1 closes to "Name  Cork packaging  Change"; **2 Schema** is open and says "Not available in this version."; the side list says **Cork packaging so far**, Name **Done**. |
| Reload the page, or stop Kyubi (Ctrl+C), start it again and log in | The page opens on **2 Schema** with the name kept. |
| **Change** on step 1 | The name is back in the field, with "Kept by Kyubi. Changed by local-operator, <time>." |
| **Ask** at the top right | "Setting up a site by describing it to Ask is not available in this version. Use the form." and **Open Form**. |

The draft is held by Kyubi, not by the browser, in the state folder. It never changes the
running configuration:

```bash
cat "$HOME/kyubi-first-slice/state/setup-draft.json"
```

Expect:

```text
{
  "site_name": "Cork packaging",
  "changed": {
    "by": "local-operator",
    "at_ms": <the time you pressed Enter>
  }
}
```

Each change is sealed in the access log first, as a `set_up` `apply` by you.

## When it goes wrong

- **Two people on one draft**: open the page in two windows, type a different name in each, and
  continue in the first, then in the second. The second says "Someone changed this setup since
  you opened it. It has been loaded again; look at it before you go on." and shows the first
  name; nothing of the second is kept.
- **A name Kyubi cannot take** (two lines pasted in, a control character, or longer than the
  `cell_bytes` limit in `screens.toml`): "Use one line of plain text, no longer than Kyubi
  allows." under the field; nothing is kept.
- **Kyubi stopped** with the page open: "No answer from Kyubi, so nothing is shown here." in
  place of the form; nothing typed is sent until it answers again.
- **The draft file damaged by hand**: the form says "Kyubi cannot read this right now." and
  Kyubi's log says "the set-up draft cannot be read"; it is never shown as an empty draft.
