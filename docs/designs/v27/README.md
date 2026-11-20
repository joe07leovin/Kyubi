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
| source.html | Source detail | one adapter: health now, plant side, what it feeds, package |
| form.html | Set-up Form | add a source: step list as progress and summary, one step in view, live / reconnects marked per field, Next bottom right, Close keeps the draft |
| questions.html | (superseded by decisions.html) | kept for the record |
| tokens.html | Dial tokens | grounds, inks, edges, markers |

Rules these screens carry (also in the UI skill and the design system):
- Each arrow carries its own state: solid flowing, gilt dashed stale, red dashed with a cross
  down. One box and one arrow per adapter; never a shared bus.
- Adapter icons are single-colour line icons that each package ships as data (icons.js here
  stands in for that); none are baked into web code.
- One word per concept: Model (the plant as known), Ontology (the definitions).
- Little text: labels, values and one action; no subtitles, no explanatory sentences.
- Forms follow the design system: labels above inputs (the mockup's side labels are a sketch).
