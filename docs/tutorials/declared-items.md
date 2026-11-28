# Machines the plant knows about before it measures them

A new house has a plan before it has furniture. The plan says there is a kitchen even when the
kitchen is empty. Kyubi now reads a plant the same way: a confirmed drawing says which machines
exist, and tags are moved in afterwards. A machine with no tag is "known, not measured". It is
not missing.

## Try it

The example is `testdata/documents/filter-hall.dexpi.xml`: an invented filter hall with 24 items
(tanks, pumps, filter cells, blowers, valves and six instruments). The test plant has two machines.

1. On a test site with document storage enabled, open **Model › From drawings › Add a document**
   and choose the file. Kyubi reads it and proposes where to file it. Nothing in **Model › Plant**
   changes yet: a drawing that was only read declares nothing.
2. Confirm the drawing. Open **Model › Plant**. Expect a new group named after the drawing with
   24 machines in it, each marked **Known, not measured**. The machines the plant had are still
   there, unchanged; each reads its count of measures followed by **in no document**, because no
   drawing names them yet.
3. Select `t-302`. It opens like any machine: its type is a tank (the drawing's own word for it,
   looked up by number in the dictionary), and its list of signals is empty.
4. Open its **Relationships** tab and look at what is waiting. The drawing's pipes between two
   of its own items are proposed, for example `p-311` feeds `f-321`. Approve one.
5. On **Site › Tags**, place a tag on `p-311`: give it the place the declared machine has (the
   drawing's group, at every level the group fills) and the machine's name. Back in
   **Model › Plant**, `p-311` now shows its measure and no longer says "Known, not measured". It
   is the same machine: the relationship you approved is still on it.
6. Decline the drawing (withdraw it). The 23 machines only the drawing knew are gone from the
   plant. `p-311` stays, because a tag is mapped to it, and reads **in no document** again.

The same steps as a check you can run from the repository:

```sh
cargo test --locked -p kyubi-role-screen --lib declared_tests
```

Expect four tests to pass. They upload the drawing to a real engine, confirm it, count 24 new
machines beside the two the plant had, approve a pipe between two declared machines, map a tag
to one of them and check its identity did not change, withdraw the drawing, and restart. The
fourth uploads a damaged drawing and checks that only its sound items are declared.

A machine of the plant that the drawing also names (same name) is not declared a second time:
it is matched, and from then on it reads its measures without "in no document".

For the size it is built for, 5,000 declared machines and 20,000 tags:

```sh
cargo test --locked -p kyubi-documents --lib five_thousand -- --nocapture
cargo test --locked -p kyubi-base --lib five_thousand -- --nocapture
```

Each prints one line with the time taken and the bytes held.

## Where a declared machine sits

A drawing does not say which area a pump is in. Until a person says, the machine sits under the
site, in a group named after its document. The rule and its limits are data, in
`config/documents.toml` under `[declared]`:

- `group`: the group's name (`{document}` is the document's name);
- `items`: the most declared machines the plant holds;
- `name_bytes`: the longest name taken from a document;
- `closed`: how many closed declarations are kept ready to show.

A site changes them in its own `documents.toml`, beside its configuration.

## When it goes wrong

- **A machine from the drawing is not in the plant.** Its name or its identifier in the file was
  empty, longer than `name_bytes`, or held a control character; or the file used one identifier
  for two items; or the plant already holds `items` declared machines. Kyubi does not cut a name
  or pick one of two: it leaves the item out and writes one line to its log with the count and
  the first reason.
- **The same machine is there twice.** A tag was placed on a machine with the same name in a
  different area or with another spelling. Kyubi does not yet join two machines by name; place
  the tag in the drawing's group, under the drawing's name for the machine.
- **"Conflict" when approving a relationship.** The drawing was confirmed or withdrawn while you
  were looking. Open the list again; a relationship to a machine that is gone is no longer offered.
- **Nothing is declared after confirming.** The site has no schema with a machine level, so
  there is no place to put a machine. Choose a schema in set-up, then confirm any document again.
