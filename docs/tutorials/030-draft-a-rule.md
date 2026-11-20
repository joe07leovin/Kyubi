# Draft a rule from a sentence

Ask works like a colleague who writes up a first draft for you to review. Describe what
should happen. You get a plain-language summary, the assumptions, and the check result.
A draft has no authority to run.

## Try it with recorded answers

From the repository root in PowerShell, replay three sentences against a fixture of the demo
plant's confirmed temperature readings. This uses recorded answers and needs no model key.

```powershell
cargo test --locked -p kyubi-role-rules demo_sentences -- --nocapture
```

The test shows the two successful summaries:

```text
kyubi rules draft "Flag tank TK-201 above 80 degrees Celsius"
For each tank, raise a flag when temperature is above 80, limited to equipment where the equipment name equals "TK-201". Read temperature in degrees Celsius.
Assumptions: none reported
Check passed. This is a draft for review.
Replay is pending evaluator support.

kyubi rules draft "Flag reactor R-103 below 20 degrees Celsius"
For each reactor, raise a flag when temperature is below 20, limited to equipment where the equipment name equals "R-103". Read temperature in degrees Celsius.
Assumptions: none reported
Check passed. This is a draft for review.
Replay is pending evaluator support.
```

The third sentence uses a name absent from the demo model. Ask stops before contacting a provider.

```text
kyubi rules draft "Flag unknown equipment above 80 degrees Celsius"
kyubi: No thing or kind was found for: flag, unknown, equipment, above, 80, degrees, celsius
```

## Use your site's mapping

Select a workspace with a confirmed mapping and dictionary. In the configuration directory,
copy `connectors/ask-local/provider.toml` or `connectors/ask-claude/provider.toml` alongside
`site.toml`. For the local profile, set its loopback endpoint and model, then calculate its pin with
`(Get-FileHash ./provider.toml -Algorithm SHA256).Hash.ToLowerInvariant()`.
Use the Claude profile for an external provider and set its credential using the referenced
environment variable. Review the profile again after any edit.

```toml
[ask]
provider = "local"
rules_pack = "../rules-packs/default/pack.json"
# settings_file = "settings/plant-a.yaml"
actions = []

# Attach a single-site workspace, or scope a shared mapping to this site.
# [ask.context_scope]
# field = "site"
# value = "plant-a"

[ask.limits]
sentence_bytes = 4096
slice_bytes = 16384
items = 64
relation_steps = 2
request_bytes = 262144
response_bytes = 262144
document_depth = 64
timeout_seconds = 90
retries = 1

[ask.providers.local]
file = "provider.toml"
sha256 = "<reviewed lowercase digest>"
network = "loopback"
```

Use `external_https` for the Claude profile. An offline model must answer on the same computer
as Kyubi. Set `constrained = false` in its profile if it accepts plain JSON output only.

```powershell
kyubi rules draft "Flag tank TK-201 above 80 degrees Celsius"
```

If provider selection is absent, you see `Ask is not set up here`. If a response keeps
referencing an unavailable reading or target, you see `Could not draft a checked rule` and
the reason. Replay depends on evaluator support.
