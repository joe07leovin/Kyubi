# Teach Kyubi a machine's meaning

A dictionary pack is like an engineer's pocket handbook: it says what a machine
normally has. It proposes hints; it does not approve mappings or operate equipment.
You can layer a company's handbook over the sample without editing Kyubi.
This is an offline loading check using disposable fixtures. The planned operator
workflow uses Ask proposals, rehearsal and signatures; it is not implemented here.

## Try a company sentence

From a built checkout in Windows PowerShell, create disposable configuration:

```powershell
$trial = Join-Path $env:TEMP ('kyubi-dictionary-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory "$trial/dictionary" -Force | Out-Null
Copy-Item context/dictionary/ont-001.toml "$trial/dictionary/sample.toml"
Copy-Item testdata/dictionary/company-good.toml "$trial/dictionary/company.toml"
@"
[edge]
id = 'dictionary-demo'
state_dir = '$trial/state'
[dictionary]
directory = '$trial/dictionary'
packs = ['ONT-001', 'company']
"@ | Set-Content "$trial/channels.toml" -Encoding utf8
Get-Content "$trial/dictionary/company.toml" | Select-String '^sentences'
.\target\debug\kyubi.exe --config "$trial/channels.toml" ontology show | Select-String 'tank'
```

The company sentence is `tank usually has flow`. In the tank's rule row, **Can
have** now includes **flow**. The grammar words live in the pack too; another
language supplies another table.

Now try a contradiction:

```powershell
Copy-Item testdata/dictionary/company-bad.toml "$trial/dictionary/company.toml" -Force
.\target\debug\kyubi.exe --config "$trial/channels.toml" ontology show
```

Expect a nonzero exit and a cause naming `sample.toml`, `company.toml`, `tank must
have level` and `tank must not have level`. No fallback or live configuration
activation occurs. Restore the good file to continue using this configuration.

## Trace a seed hint to its source

From the repository root, inspect a measurement Kyubi can suggest for a pump:

```powershell
$seed = Get-Content ontology/ont-001.json -Raw | ConvertFrom-Json
$pump = $seed.equipment_classes | Where-Object name -eq 'pump'
$pump.draft_rules | Where-Object target -eq 'ambient-temperature' |
  Select-Object status, target, @{Name='source'; Expression={$_.provenance.source}}
```

Expect one row with `draft`, `ambient-temperature` and `Pumps`. The source ID on that rule identifies the variable in the pinned NodeSet. A pump can omit the measurement. The draft creates no mandatory signal or schema constraint. An empty result means this seed has no matching rule.

## A setpoint is different from a reading

The offline simulator lists contain one tag each. They supply independent truth
to the real mapping suggester, with no PLC, broker or network:

```powershell
foreach ($case in 'setpoint', 'reading', 'unsure') {
  Write-Output $case
  .\target\debug\kyubi-context-bench.exe score --set "testdata/dictionary/$case" |
    Select-String '^field:(quantity|signal_sort)\s'
}
```

The columns after each field are **right, wrong, unsure, uncovered**. `quantity`
is **1, 0, 0, 0** in all three cases. For `signal_sort`, expect **1, 0, 0, 0**
for `TK201_LVL_SP` (setpoint) and `TK201_LVL_PV` (reading); expect **0, 0, 1, 0**
for `TK201_LVL` (no sort word). A guessed sort still needs its own confirmation.
Without dictionary selection there are no dictionary hints; without naming packs
there are no naming guesses. For a missing tool, build the checkout with the
[build preflight](../adapter-starter-kit.md) before retrying.

## Register a site language

Read the catalog with `Client.languagePacks()`. Use its `revision` to review
`{ operation: 'language_add', language: 'de-CH' }` with `Client.reviewLanguage`.
Apply the returned review through Context, wait for the job to finish, then read
the catalog again. The new tag has the dictionary's concept totals and zero
accepted or proposed translations. A second registration of the same tag is
refused. If another registration changes the catalog, fetch its revision and
review again.

The catalog reports the display fallback order, the site's selected language
when configured, and the dictionary's base language. For a site override, set
`[label_fallback]` in `screens.toml` with `order = ["output", "site", "dictionary", "alias"]`
and, for example, `site_language = "de"`. Fallbacks affect the display policy.
A German wording does not fill the Swiss German review table.
