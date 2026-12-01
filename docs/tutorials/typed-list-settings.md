# Lists declared by the package

A list is like a labelled tray: the label may be translated, while its contents still have
the same shape. Packages now declare lists and their element type explicitly. The form no
longer guesses from help text or an example that happens to be empty.

## Try the disposable checks on the build machine

```text
cargo test --locked -p kyubi-adapter-contract --test main -- typed_lists::
cd web
npm test -- src/features/setup/fields.test.ts src/features/setup/ConnectionStep.test.tsx
```

Expect all selected tests to pass. The form walk adds a simulated connection with localized
help, keeps a mixed-type paste visible with a field error, disables Save/Test, then accepts
Windows line endings and sends exactly the declared array. It uses the normal setup form
and a disposable fake engine; no source is contacted. Follow the lane’s scoped local checks;
the full affected gate and browser acceptance run through the coord mini queue, never by SSH.

## Declare the shape

In a package's existing setup file:

```toml
[fields.kind]
type = "list"
element = "string"
unique = true
```

`string` entries are single-line text. They use the existing line editor and are sent as a
JSON array, without converting numbers or objects to words, trimming entries or dropping
invalid ones. `unique` declares whether duplicates are allowed. The existing field byte
budget applies before parsing and sending; changing the help, label or default never changes
the transport shape.

An object list declares `element = "object"` instead. Empty `[]` is still an object list;
Modbus polling groups are one example, resolved from the adapter's actual parser. Object
contents remain adapter-owned. Existing object-value editing is retained in this scoped
change; objects are never passed through the string line editor or rewritten on send (which
could round a large integer). A new structured object editor is outside this fix.

A text field stays text even when its help says “JSON array”. Mixed elements, null, nested
arrays in place of objects, forbidden controls and excessive bytes refuse. The engine
repeats type/byte checks before activation, so bypassing browser checks grants no permission.
Existing package values and draft data stay in their original JSON-array wire format;
installing changed declarations follows the normal reviewed package path.
