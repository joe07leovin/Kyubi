# Choose the vocabulary for a site

A sector pack works like a reference book. You can search the whole book, while your site's working list starts with the words found in its tags. Provisioning uses Python 3.11 or newer with SQLite. The collector reads the published dictionary at configuration capture. Collection has no catalogue lookup on the reading path.

## Try it with a simulator export

From the release directory or checkout, use a new site folder. In PowerShell:

~~~powershell
$site = Join-Path $env:TEMP ("kyubi-vocab-" + [guid]::NewGuid())
py -3 ontology/site_packs.py available
py -3 ontology/site_packs.py --site $site setup --packs water process
@("tag","Tank","Zylotron") | Set-Content -Encoding utf8 "$site/tags.csv"
py -3 ontology/site_packs.py --site $site sync --tags "$site/tags.csv"
py -3 ontology/site_packs.py --site $site list
py -3 ontology/site_packs.py --site $site search pressure --limit 5
py -3 ontology/site_packs.py --site $site kind-proposals
py -3 ontology/site_packs.py --site $site approve Zylotron equipment_classes site-zylotron
py -3 ontology/site_packs.py --site $site promote site-zylotron "$site/shared-kinds"
~~~

On Linux or macOS use `python3` in place of `py -3`. The ranked list includes tank with one observed tag. Search also returns dormant records with zero hits. Zylotron appears in the proposals until approval. Approval persists its site identity. Promotion produces a folder containing pack.json, ready to copy under ontology/packs and select on another site.

## Attach it to Kyubi

Choose vocabulary folders on the Windows components page, in macOS Customize, or at the Linux terminal prompt. For unattended installation, set `KYUBI_SECTOR_PACKS` to the desired comma-separated folder names in the installer's environment. This opt-in requires Python 3.11+ for provisioning (on Windows, the machine-wide Python launcher). The installer creates the site index under its data directory and attaches the projected dictionary to the first settings. Existing settings survive reinstalls.

For site setup, run the setup command against the site's own vocabulary state directory. It prints the dictionary section for a new configuration or for review in the site's normal configuration workflow. Preserve any existing custom dictionary layers when reviewing a switch. Restart the collector after activating the configuration. Reuse this directory for subsequent pack selections, evidence and approvals. Setup with an empty pack selection retains core and site kinds.

Use the site's actual mapping CSV for evidence. With the standard layout, put the ontology state next to mapping.csv. Setup, sync, list, search and proposal review notice changes to that CSV. A supplied --tags path is remembered for later refreshes. Pack admission and indexing occur at setup or sync. Repeating sync on unchanged packs reuses the index. Searches rank matched records first. An ambiguous tag remains open for review.

A pack with malformed fields, an unreviewed external source identity or a licence hold fails admission. Its proposed update rolls back. External identities require a reviewed provenance entry in the installation's rights ledger. Site-authored terms retain their own site URI when promoted. Used term names stay pinned across pack replacements. Shared and site terms whose role has no ONT-001 mapping column remain accessible in the site catalogue.

## Use the vocabulary in the running engine

After selecting the dictionary in the engine settings, open Ask and type the beginning of a term. The suggestion reads the same site index as the search command. Rule questions and data questions use a bounded vocabulary context. Relationships shows the site's evidenced equipment kinds and the source-declared broader classes of the selected machine's kind when available. Decisions → Ontology lists unmatched and ambiguous tag evidence. Approve a term with the site approval command above, then refresh the web view to see it leave the inbox.

The collector opens the selected dictionary's active.toml at configuration capture. The web engine reads ontology.sqlite alongside that dictionary folder for ranked lookups, dormant searches and proposals. Run sync after changing the tag export. An open web engine sees committed index updates on its next request. Restart after changing the configured dictionary directory.
