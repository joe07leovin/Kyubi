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
| **New site** at the top right of **All sites** | **Set up a new site**, with **Close** where New site was. Under it: "Kyubi keeps each step when you continue, and Close keeps it; nothing runs until you sign." At the left, the steps 1 to 6 with **1 Name** marked and "Next: type the site’s name"; under them **Start from a template** and **Ask instead**. At the right, only **Name**: "What is this site called?", **Why this step**, the **Site name** field and a greyed-out **Continue** at the bottom right. |
| Type `Cork packaging` in **Site name** | The title becomes **Set up Cork packaging** as you type. |
| Press **Enter** (or **Continue**) | In the list, Name gets a tick with "Cork packaging" under it; **2 Schema** is marked with "Next: pick a schema". At the right, **Schema** says "Not available in this version.", with **Back** and a greyed-out **Continue**. |
| **Close**, then **New site** again; or reload; or stop Kyubi (Ctrl+C), start it again and log in | The page opens on **Schema** with the name kept, and "Kept by Kyubi until signed; Close keeps it. Last changed by local-operator, <time>." |
| **Back**, or the ticked **Name** in the list | The name is back in the field. |
| **Ask instead** or **Start from a template** | At the right: "… is not available in this version." and **Back to the steps**. |
| **Viewing as** at the top | `local-operator, operator`; `observer (needs its own login)` is listed but cannot be chosen: a role comes with its own login. |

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
