# v27 screens (owner 2026-11-20)

Agreed with the owner screen by screen on 2026-11-20. Open the HTML files in a browser at
1280x720 first; `?theme=dark` shows the midnight dial. Sample names only (Group, Site A, A1,
VSD-1): real plant data never goes in the repo. Rows tagged EXAMPLE show a layout state the
sample plant does not have.

| File | Screen | One job |
|---|---|---|
| home.html | Home (Nexo) | all sites: sites in, Nexo (model, cross-site rules, replica, sealed vault), enterprise outputs out; enterprise model tree below |
| site.html | Site | one site: each source its own box and arrow into Kyubi (model, rules, sealed log, sealed vault), each output its own box and arrow out; machines below |
| model.html | Model, Plant tab | the real plant as an explorer tree (place folders, machines, signals); selected machine's measures (kind, from, trend, now, age); connects and definition |
| types.html | Model, Ontology tab | the definitions as a graph (is a, has part, can act on); selected definition's must / can / must not have |
| decisions.html | Decisions | one place for everything a person decides (names, rules, ontology, writes): grouped, one action per row, one confirm |
| setup.html?step=1..6 | Set-up Form | set up a site in six steps: Name, Schema (how Kyubi exposes the site, editable levels and machine types), Sources (this site's list; add from network suggestions or NuGet-style adapter cards; settings open in place, step=33), Tag names, Outputs (same shape; used by your other sites), Check and sign (one group per step with Edit) |
| tokens.html | Dial tokens | grounds, inks, edges, markers |

Rules these screens carry (also in the UI skill and the design system):
- Each arrow carries its own state: solid flowing, gilt dashed stale, red dashed with a cross
  down. One box and one arrow per adapter; never a shared bus.
- Adapter icons are single-colour line icons that each package ships as data (icons.js here
  stands in for that); none are baked into web code.
- One word per concept: Model (the plant as known), Ontology (the definitions).
- Little text: labels, values and one action; no subtitles, no explanatory sentences.
- Selection: one step darker than the box, NOMOS galvanised blue-grey (--sel-bg), ink in the blued-steel family; no inner line, no near-black.
- Adapters list like NuGet packages: icon, name, version and installed state, one line, tags; all from the package manifest.
- Forms follow the design system: labels above inputs (the mockup's side labels are a sketch).

More screens (owner 2026-11-20, afternoon):
| File | Screen | One job |
|---|---|---|
| rules.html | Rules | list + the selected rule: as asked (quote), then When / Only if / Do cards with live state; on/off switch; change by asking |
| rule-edit.html | Rule · Change | ask a change; v3 and proposed v4 side by side (changed, added, removed); send for approval |
| rule-history.html | Rule · History | versions with who asked and approved, Git commits, a Git change waiting in Decisions; the rule as a YAML file (generated, read only) |
| rule-promote.html | Rule · Sites | offer a rule to other sites: fits (bound to their machines), missing, each site approves |
| ontology.html | Model · Ontology | the whole ontology: plant, events (observation, anomaly, alarm, batch run), business (batch, ticket, work order, order) and how they connect |
| types.html | Model · Ontology · equipment kinds | the equipment definitions graph |
| drawings.html | Model · From drawings | a P&ID read and matched to the live plant; what it adds; confirm |
| documents-plc.html | Model · From drawings · a PLC file | mock, waiting for the owner (2026-11-25): one PLC program file in three sections: the file and its one action (file it), the machines it describes (fixed columns, Decisions' confidence bar), all findings searchable with backup twins folded; places as "line N" or "POU X, line N", never "page"; synthetic fixture. Pictures: documents-plc.mock-1280x720.png, documents-plc.mock-1366x768.png, documents-plc.mock-all-findings-1280x720.png |
| learning.html | Learning | learned models (anomaly, classification, forecast): learns from, checked against answers, versions waiting in Decisions |
| teach.html | Teach something new | Ask, templates, learning packs, bring your own (ONNX, ML platform) |
| settings.html, settings-git.html | Settings | people and roles, on duty, reach them by (notify adapters); Git sync both ways, changes from Git wait in Decisions |
Rules carry no pipelines or node editors: the asked sentence plus When / Only if / Do cards. Notify (Teams, Slack, email, SMS) is an output adapter. "Used by" on every signal; Home shows the week's value and data in use.

Site as one screen (owner 2026-11-20): site.html (Overview) · site-in.html · site-out.html · site-kept.html (sealed log, chain, vault) · site-writes.html (writable points, request waiting with checks, audit). Writes moved off the rail into Site. Ask: ask-setup.html (fills the Form, never takes secrets), ask-rules.html (pins down vague words, drafts cards, tests on 30 days).
Charts: uPlot bundled (offline, ~45 KB, MIT; passes the npm licence check) for trends; own small SVG for sparklines; all from the trend read side (min/max/avg/count/gaps per bucket). Charts are customisable live (window, zoom, compare signals, bands, thresholds, event marks) and savable as views (data, shareable, pinnable), also by asking.

Ask rules, live: ask-rules-live.html (2026-11-21; the real Claude draft for the seal-temperature sentence in the Rules screen: For each / When / Do cards, the assumptions to confirm in the Ask panel).
Install: install-wizard.html (2026-11-21; Windows, macOS and Linux installers ask only the box's role, then one browser wizard on every system: admin, recovery key, first site; ?v=win|mac|lin|web).
First run: first-login.html (sign in) and first-run.html (empty Kyubi: one start, three steps, what is already on the network). Screens closed 2026-11-20; the other six Settings pages follow the Settings pattern without mocks.

Built screens (web pass, 2026-11-20): beside each file, `<file>.built-<width>x<height>-<theme>.png`
at 1280x720 and 1366x768, light and dark, taken against the fake engine (simulator data only):
site (Overview), site-in, site-out, site-kept, decisions, rules, rule-edit, rule-history,
rule-promote, ask-rules (sample rules answered at the browser: the front door serves no rules
yet), and setup-1 to setup-6 with setup-33 (a source's
settings open in place) and setup-2-edit (a level renamed, a machine type added). Site keeps
the fake engine's stopped-source banner; the other shots hide it so the screen shows.

Model · Schemas (schemas.html, owner 2026-11-20): one model shown many ways. Each schema is data (levels bound to ontology types, naming rules, a filter, hand overrides); Kyubi computes each schema's names as a read side kept current from the log; each output and API face picks a schema and a protocol; names sent back are looked up to the one real signal. Kyubi is the site's namespace: one model, any number of schemas.

Greenfield (greenfield.html): Form step 1 'Name and start' with standard templates as cards and the optional starter stack (historian, dashboards; open source; the customer runs them; no broker). DevOps (settings-deploy.html): Settings › Deployment: export for one box (Compose), Kubernetes (Helm), servers (Ansible), cloud (Terraform); firewall rules, certificate requests, secrets as references only; previews; to Git as a pull request; Run it here for one box.
