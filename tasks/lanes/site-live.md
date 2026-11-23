# Lane: site-live

Branch `main-work/site-live` from `main-work/live-fixes`. The owner's first live data screens
(Site › Overview, In, Kept on the real plant, MQTT/Sparkplug).

| Ask | Done | Proof |
|---|---|---|
| "Site not named" though set-up named it | the overview takes the site from screens.toml, else from the signed set-up's name (only once a sign was applied) | role-screen test `the_name_given_in_a_signed_set_up_names_the_site…` |
| Page and tab padding | page 24 (32 from 1280 px wide); title block, tabs and the tab's body 24 apart on every screen (the screen's wrapper is a column with that gap) | Cypress site-live: 24 px under the tabs on Overview, In, Kept; light and dark; 1280x720 and 1366x768 |
| Overview plates | the In → Kyubi → Out flow is a plate (24 padding); Machines a plate below it; Selected a plate beside Machines, tops aligned | pictures |
| In: tag column | names never wrap letter by letter: a minimum width, an ellipsis, the whole name on hover, mono | |
| In: value cell | a source's own JSON (`{"value":4.09,"status":["no_birth_seen"]…}`) shows its value (with unit); its status flags as small chips in the warn tint, in Quality; the raw text behind "Show raw" | readingJson test |
| In: source row spacing | the live state, rate and tags apart (gap from the status component) | |
| Kept "not working" | the Kept tab and the log's account no longer hide when the engine has no size measurement (they did: a live box showed nothing); the head hash short with the whole on hover; chain "holds since record 1" as the ok state | SiteScreen tests (account without a size) |
| Kept trend for raw-only signals | the read side refuses an unknown signal (not found): the trend says "No values to draw yet: these readings are still raw."; "did not answer" only when the engine did not answer | readingJson test |
| Kept overflow | chips end in an ellipsis (full name on hover), the add-signal list never widens the page | Cypress: no sideways scroll at 1280 and 1366 |

Pictures: docs/designs/v27/ux-polish/site-live.{overview,in,kept}-{1280x720,1366x768}-{light,dark}.png.

## Not in this lane

- The visualiser's legend is drawn inside its sandbox; its width is the package's, not the page's.
- A refusal naming its field, the generic Connect/Discover form (mockups first), Ask panel,
  rule-tests (mockup missing): next.
