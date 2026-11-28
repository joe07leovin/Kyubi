# Read an engineering export as evidence

An export is like a numbered wiring schedule: two machines can have the same printed label,
while their source numbers still identify different things. Kyubi keeps those source IDs,
labels and connections together. A reviewed profile can propose the schema's `drives` relation;
an ordinary wire alone cannot prove which machine drives another.

## Try it

Use a newly built Kyubi with screens installed on PATH, from the repository root. This creates
a disposable local box; it does not use an existing site's settings or trust. The sample is
hand-generated, not a verified export from a commercial engineering application.

```powershell
$example = Join-Path $env:TEMP ("kyubi-engineering-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $example | Out-Null
$state = (Join-Path $example 'state').Replace('\', '/')
[IO.File]::WriteAllText((Join-Path $example 'kyubi.toml'), "[edge]`nid = `"engineering-example`"`nstate_dir = `"$state`"`n")
$profiles = [IO.File]::ReadAllText((Join-Path $PWD 'testdata/documents/electrical/site-profiles.toml')).Replace('[profile', '[engineering.profile')
$settings = [IO.File]::ReadAllText((Join-Path $PWD 'config/documents.toml'))
[IO.File]::WriteAllText((Join-Path $example 'documents.toml'), $settings + "`n" + $profiles)
kyubi --config (Join-Path $example 'kyubi.toml') first-run start
kyubi --config (Join-Path $example 'kyubi.toml') run
```

Open the local URL printed by Kyubi. Complete the first-admin and recovery-key steps using
the code printed on your own terminal. Store the recovery key privately. Do not paste it into
chat or a command log. This creates the data keys required for encrypted document storage.

On **Model → From drawings**, use **Add a drawing** to upload
`testdata/documents/electrical/example-loop.aml`. Expect **Engineering export**, five findings:
two machine-kind candidates, two source labels, and **D-1 drives M-1** with source IDs
`drive-1` and `motor-1`. These are document proposals. This empty example box has no model
machines to bind. On a populated site, uniquely matching source items can offer explicit
source-ID-to-machine bindings in the filing review; ambiguous labels offer none. Confirming
that review accepts those bindings, then the typed relation waits as an individual proposal
in Decisions. It is not a confirmed model relation until separately approved there. A link ID
absent from the active schema never falls back to another relationship.

Upload the same file again: one version remains. Stop normally with Ctrl+C and restart the
last command: the same five findings return from sealed evidence, still unconfirmed unless
you explicitly confirmed them. Decisions and stored source status remain separate from the
reader's confidence.

For a watched-folder example, stop Kyubi, then in the same PowerShell session:

```powershell
$watched = Join-Path $example 'documents/engineering'
New-Item -ItemType Directory -Force -Path $watched | Out-Null
Copy-Item testdata/documents/electrical/example-loop.aml (Join-Path $watched 'same-version.aml')
kyubi --config (Join-Path $example 'kyubi.toml') run
```

The same bytes are the same version, rather than another set of facts. With no site semantic
profile (remove only this disposable box's engineering profile settings before starting),
shipped profiles keep the two labels and raw connectivity: three findings, no guessed machine
kind or `drives`. An explicitly empty profile set produces no guesses.

## What is supported and what can go wrong

The first reader accepts the configured CAEX XML editions and exact object/interface reference
forms. Other XML list layouts use the same mechanism with another data profile. It does not
read native CAD projects or claim that every vendor's export is supported. Spreadsheets and
text exports were researched; this reader does not yet interpret their engineering semantics.
Producing exports can require a licensed vendor module. No vendor SDK, class library or schema
is bundled. External reference files, paths and URLs are never opened.

In a COPY of the sample, replace `motor-1:in` with `missing:in`, then upload it: expect refusal,
no partial graph and no replacement of the good version. Wrong edition/namespace, duplicate
IDs, DTD/entity input, ambiguous semantic rules and configured byte/node/depth/finding bounds
also refuse the whole read. Malicious-looking labels remain literal text. Refused input never
executes code or writes to a device. The document settings beside the box configuration own
all reading bounds; profile/settings changes take effect on service restart.
