# Language packs for plant names and output labels

**Proposed for review.** A German source can call a reading *Füllstand* and a Portuguese source can call it *nível*. Once confirmed, both refer to the same meaning ID. A single model can then supply Portuguese labels to one Ignition output and English labels to another.

### Pack format and import

Store versioned TOML language packs beside the ontology. Each pack declares its language tag, ontology edition and normalization profile. Each entry keys a stable ontology ID by its category (kind, meaning, unit or link). The display label and each synonym or abbreviation carry their own source reference. For example, this is the proposed record shape; angle brackets stand for evidence the importer must supply.

```toml
language = "pt"
ontology = "ONT-001"
edition = "<pack revision>"
normalization = "<profile in this pack>"

[[entries]]
category = "meaning"
id = "<existing level meaning ID>"
label = { text = "<attested preferred label>", source = "<source record and revision>" }
words = [{ text = "<attested short form>", use = "abbreviation", source = "<source record and revision>" }]
```

Extend the seed import policy with the language tags to retain from pinned sources. Preserve the source spelling, revision and licence through dictionary generation. Report missing terms by language and category. Install German and Portuguese first. Discover further packs by their metadata. With no matching pack, keep the original name available for review.

### From a source name to an ID

The source adapter decodes names using the source contract or its explicitly configured encoding. Preserve the raw evidence and report undecodable input. The naming step proposes languages from matched names; a person confirms the set for that source. A mixed source can use both indexes. Apply the selected packs’ bounded normalization operations for diacritics, compound splitting and abbreviations to lookup copies. Show the original name, matched word, language, pack revision and candidate ID. Conflicting matches stay open for review; normalization alone cannot merge identities.

### From an ID to an output

Save a label language and number/date formats with each output map. Adapters and the generator share one resolver. For each field, try the **requested language → site language → stable ID**, skipping missing or repeated choices. Mapping preview shows the resulting label and which fallback supplied it. Format numbers and dates only in display or text fields. Preserve typed values, timestamps, unit codes, bindings and target keys across language changes.

### Acceptance on the mini

Run the proof site twice with equivalent German and Portuguese tag and machine names. Compare all four kind IDs and their meaning IDs. Read back Portuguese and English labels from two Ignition outputs of the same model; include a missing-label case at each fallback. Test byte and expansion limits, invalid encodings, mixed scripts, right-to-left text and look-alikes. Preserve legitimate spelling and expose ambiguities before confirmation. With 20,000 points and two active languages, record elapsed naming time and peak memory with the commit. An architecture test derives vocabulary from installed packs and rejects language-specific tags or vocabulary tables in production source; a fixture adds a language with data alone.

Kyubi’s own interface translations and Ask-assisted translation of free-text alarms, notes and documents remain separate work.
