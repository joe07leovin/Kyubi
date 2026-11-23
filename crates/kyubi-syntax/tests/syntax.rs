//! The syntax engine end to end on the shipped packs (rules.md 14: each failure case named).
#![allow(clippy::unwrap_used)]
use kyubi_syntax::{Grammar, Model, Offer, Settings, Severity, check, infer};
use std::path::PathBuf;

fn packs() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../syntax/packs")
}

fn settings() -> Settings {
    Settings::shipped()
}

fn isa() -> Grammar {
    Grammar::named(&packs(), "isa-5.1-tags", &settings()).unwrap()
}

fn sentence() -> Grammar {
    Grammar::named(&packs(), "rule-sentence", &settings()).unwrap()
}

fn errors(text: &str, grammar: &Grammar, model: &Model) -> Vec<String> {
    check(grammar, model, &settings(), text, text.len())
        .diagnostics
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.message)
        .collect()
}

#[test]
fn every_place_names_a_shipped_pack_and_every_shipped_pack_loads() {
    let settings = settings();
    for pack in settings.contexts.values() {
        Grammar::named(&packs(), pack, &settings).unwrap();
    }
    for file in std::fs::read_dir(packs()).unwrap() {
        Grammar::load(&file.unwrap().path(), &settings).unwrap();
    }
}

#[test]
fn isa_tags_read_into_their_parts_with_meanings() {
    let model = Model::default();
    let read = check(&isa(), &model, &settings(), "PDIC-1001A", 0);
    let parts: Vec<(&str, &str)> = read
        .tokens
        .iter()
        .map(|t| (t.segment.as_str(), t.text.as_str()))
        .collect();
    assert_eq!(
        parts,
        [
            ("variable", "P"),
            ("modifier", "D"),
            ("function", "I"),
            ("function", "C"),
            ("separator", "-"),
            ("loop number", "1"),
            ("loop number", "0"),
            ("loop number", "0"),
            ("loop number", "1"),
            ("suffix", "A")
        ]
    );
    assert_eq!(read.tokens[0].meaning.as_deref(), Some("pressure"));
    assert_eq!(read.tokens[1].meaning.as_deref(), Some("differential"));
    assert!(read.diagnostics.is_empty(), "{:?}", read.diagnostics);
    // S is a modifier and a function: read greedily it would leave no function; the second
    // reading takes it as the function.
    for valid in ["TS-1", "TIC101", "LAH 22", "FQI-7", "TT-12"] {
        assert!(
            errors(valid, &isa(), &model).is_empty(),
            "{valid}: {:?}",
            errors(valid, &isa(), &model)
        );
    }
}

#[test]
fn an_invalid_tag_is_an_error_at_its_place_and_lower_case_is_said_not_refused() {
    let model = Model::default();
    let read = check(&isa(), &model, &settings(), "T@C-1", 0);
    let error = read
        .diagnostics
        .iter()
        .find(|d| d.severity == Severity::Error)
        .unwrap();
    assert_eq!((error.span.start, error.span.end), (1, 2));
    assert!(errors("TIC-", &isa(), &model)[0].contains("loop number is missing"));
    assert!(errors("TIC-12345678", &isa(), &model)[0].contains("unexpected text"));
    assert!(errors("", &isa(), &model)[0].contains("empty"));
    let lower = check(&isa(), &model, &settings(), "tic-101", 0);
    assert!(
        lower
            .diagnostics
            .iter()
            .all(|d| d.severity == Severity::Info)
    );
    assert!(lower.diagnostics[0].message.contains("upper case"));
}

#[test]
fn a_valid_tag_not_in_the_model_is_a_placeholder_and_a_typo_gets_did_you_mean() {
    let model = Model::new(["TIC-101", "PIC-200"], &settings());
    let read = check(&isa(), &model, &settings(), "TIC-102", 0);
    assert_eq!(read.diagnostics.len(), 1);
    assert_eq!(read.diagnostics[0].severity, Severity::Warning);
    assert_eq!(read.diagnostics[0].did_you_mean, ["TIC-101"]);
    let typo = check(&isa(), &model, &settings(), "TIC-10O", 0);
    let error = typo
        .diagnostics
        .iter()
        .find(|d| d.severity == Severity::Error)
        .unwrap();
    assert_eq!(error.did_you_mean, ["TIC-101"]);
    assert!(
        check(&isa(), &model, &settings(), "TIC-101", 0)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn the_cursor_gets_the_next_valid_parts_and_real_names() {
    let model = Model::new(["TIC-101", "TIC-102", "TI-9"], &settings());
    let read = check(&isa(), &model, &settings(), "TIC", 3);
    let offers = |kind: Offer| -> Vec<String> {
        read.suggestions
            .iter()
            .filter(|s| s.offer == kind)
            .map(|s| s.insert.clone())
            .collect()
    };
    assert!(offers(Offer::Separator).contains(&"-".to_owned()));
    assert!(
        offers(Offer::Token).contains(&"R".to_owned()),
        "a fourth function letter may follow"
    );
    assert_eq!(offers(Offer::Name), ["TIC-101", "TIC-102"]);
    let start = check(&isa(), &Model::default(), &settings(), "", 0);
    assert!(
        start
            .suggestions
            .iter()
            .any(|s| s.insert == "T" && s.label == "temperature")
    );
}

#[test]
fn a_rule_sentence_reads_its_words_and_names_and_says_what_is_wrong() {
    let model = Model::new(["press-3/temperature", "press-3/speed"], &settings());
    let good = "when press-3/temperature is above 80 °C";
    let read = check(&sentence(), &model, &settings(), good, good.len());
    assert!(read.diagnostics.is_empty(), "{:?}", read.diagnostics);
    assert_eq!(read.tokens[1].segment, "signal");
    let typo = check(
        &sentence(),
        &model,
        &settings(),
        "when press-3/temprature is above 80",
        0,
    );
    assert_eq!(typo.diagnostics[0].did_you_mean, ["press-3/temperature"]);
    let word = check(
        &sentence(),
        &model,
        &settings(),
        "whne press-3/speed is above 3",
        0,
    );
    assert_eq!(word.diagnostics[0].did_you_mean, ["when"]);
    let unit = check(
        &sentence(),
        &model,
        &settings(),
        "when press-3/speed is above 3 furlongs",
        0,
    );
    assert_eq!(
        unit.diagnostics
            .iter()
            .map(|d| d.severity)
            .collect::<Vec<_>>(),
        [Severity::Info]
    );
    assert!(
        errors("when press-3/speed is", &sentence(), &model)[0].contains("comparison is missing")
    );
    let partial = "when press-3/s";
    let next = check(&sentence(), &model, &settings(), partial, partial.len());
    assert_eq!(
        next.suggestions
            .iter()
            .map(|s| s.insert.as_str())
            .collect::<Vec<_>>(),
        ["press-3/speed"]
    );
    let after = "when press-3/speed is ";
    let words = check(&sentence(), &model, &settings(), after, after.len());
    assert!(words.suggestions.iter().any(|s| s.insert == "above"));
}

#[test]
fn completion_over_a_hundred_thousand_tags_is_bounded_by_the_prefix_and_the_answers() {
    let letters = [
        "TIC", "PIC", "FIC", "LIC", "TT", "PT", "FT", "LT", "TI", "PI",
    ];
    let names: Vec<String> = (0..100_000)
        .map(|i| format!("{}-{:05}", letters[i % letters.len()], i / letters.len()))
        .collect();
    let settings = settings();
    let model = Model::new(names.iter().map(String::as_str), &settings);
    assert_eq!(model.len(), 100_000);
    let prefix = "TIC-04";
    let read = check(&isa(), &model, &settings, prefix, prefix.len());
    let names: Vec<&str> = read
        .suggestions
        .iter()
        .filter(|s| s.offer == Offer::Name)
        .map(|s| s.insert.as_str())
        .collect();
    assert_eq!(names.len(), settings.suggestions);
    assert!(names.iter().all(|n| n.starts_with(prefix)));
    // Work: the prefix read a few times, the names found (each about its length), and one
    // bounded did-you-mean search for the incomplete tag; never the hundred thousand names.
    let completion = settings.suggestions * 2 * "TIC-00000".len();
    assert!(
        read.work <= 8 * prefix.len() + completion + settings.search_nodes,
        "work {}",
        read.work
    );
    let whole = check(&isa(), &model, &settings, "TIC-04321", 9);
    assert!(whole.diagnostics.is_empty(), "{:?}", whole.diagnostics);
    assert!(whole.work <= 8 * 9 + completion, "work {}", whole.work);
}

#[test]
fn hostile_texts_are_refused_or_read_within_their_bounds() {
    let settings = settings();
    let model = Model::new(["TIC-101"], &settings);
    let huge = "T".repeat(1 << 20);
    for grammar in [isa(), sentence()] {
        let read = check(&grammar, &model, &settings, &huge, huge.len());
        assert_eq!(read.diagnostics.len(), 1);
        assert!(read.diagnostics[0].message.contains("not checked"));
        assert_eq!(read.work, 0);
    }
    let control = "TIC\u{0}-101";
    let read = check(&isa(), &model, &settings, control, control.len());
    assert!(read.diagnostics[0].message.contains("control character"));
    let nested = "(".repeat(settings.text_bytes);
    let many = "a ".repeat(settings.text_bytes / 2);
    let letters = "T".repeat(settings.text_bytes);
    for (grammar, text) in [
        (isa(), &nested),
        (sentence(), &nested),
        (sentence(), &many),
        (isa(), &letters),
    ] {
        let read = check(&grammar, &model, &settings, text, text.len() / 2);
        assert!(
            read.diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error)
        );
        assert!(
            read.work <= 8 * settings.text_bytes + 3 * settings.search_nodes,
            "work {}",
            read.work
        );
        assert!(read.tokens.len() <= settings.tokens);
        assert!(read.suggestions.len() <= settings.suggestions);
    }
    // A cursor past the end or inside a character is clamped.
    let read = check(&isa(), &model, &settings, "TÏC", 2);
    assert!(read.work > 0);
}

#[test]
fn a_bad_pack_is_refused_with_what_is_wrong() {
    let settings = settings();
    let base = std::fs::read_to_string(packs().join("isa-5.1-tags.toml")).unwrap();
    let cases = [
        (
            base.replace("from = \"suffix\"", "from = \"nowhere\""),
            "which the pack does not have",
        ),
        (
            base.replace("min = 1\nmax = 4", "min = 5\nmax = 4"),
            "do not make a range",
        ),
        (
            base.replace("A = \"suffix A\"", "AB = \"suffix A\""),
            "takes letters",
        ),
        (format!("{base}\nsurprise = true\n"), "unknown field"),
        (
            base.replace("kind = \"tag\"", "kind = \"sentence\""),
            "a sentence is words",
        ),
        (
            base.replace("name = \"isa-5.1-tags\"", "name = \"\""),
            "names itself",
        ),
        (
            "name = \"x\"\nversion = \"1\"\nlicence = \"x\"\nkind = \"tag\"\nsegment = []\n"
                .to_owned(),
            "no segment",
        ),
        (
            base.replace(
                "class = \"digits\"\nmin = 1",
                "class = \"digits\"\nfrom = \"first\"\nmin = 1",
            ),
            "not read from a table",
        ),
        ("x".repeat(settings.pack_bytes + 1), "bytes, more than"),
    ];
    for (text, why) in cases {
        let error = Grammar::parse(&text, &settings).unwrap_err().0;
        assert!(error.contains(why), "{why}: {error}");
    }
    let all_optional = base
        .replace("optional = true\n", "")
        .replace("[[segment]]\n", "[[segment]]\noptional = true\n");
    assert!(
        Grammar::parse(&all_optional, &settings)
            .unwrap_err()
            .0
            .contains("every segment is optional")
    );
    assert!(Grammar::named(&packs(), "../packs/isa-5.1-tags", &settings).is_err());
    assert!(Grammar::named(&packs(), "missing", &settings).is_err());
}

#[test]
fn a_grammar_is_proposed_from_examples_with_its_coverage_and_never_from_too_few() {
    let settings = settings();
    let examples: Vec<String> = [
        "TIC-101", "PIC-202", "FIC-303", "LIC-404", "TT-505", "odd one",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let proposal = infer("site-tags", &examples, &settings).unwrap();
    assert_eq!((proposal.covered, proposal.total), (5, 6));
    assert_eq!(proposal.outliers, ["odd one"]);
    assert_eq!(proposal.pattern, "[CFILPT]{2,3} \"-\" [0-9]{3}");
    // The proposal is a pack a person can confirm: it reads back and checks new names.
    let pack = Grammar::parse(&proposal.grammar.to_toml().unwrap(), &settings).unwrap();
    assert!(errors("PT-999", &pack, &Model::default()).is_empty());
    assert!(!errors("PT-9999", &pack, &Model::default()).is_empty());
    assert!(
        infer("few", &examples[..settings.infer_examples - 1], &settings)
            .unwrap_err()
            .0
            .contains("at least")
    );
}

fn scan_pack() -> Grammar {
    Grammar::named(&packs(), "names-in-text", &settings()).unwrap()
}

fn labelled() -> Model {
    struct Site;
    impl kyubi_syntax::Names for Site {
        fn names(&self) -> Vec<(String, Option<String>)> {
            [
                ("PT-101", "Pressure, Pump 101 discharge · bar"),
                ("PT-102", "Pressure, Pump 102 discharge · bar"),
                ("FT-101", "Flow, Pump 101 · m³/h"),
                ("P-101", "Pump 101, Packing 2"),
            ]
            .iter()
            .map(|(n, l)| ((*n).to_owned(), Some((*l).to_owned())))
            .collect()
        }
    }
    Model::from_names(&Site, &settings())
}

#[test]
fn free_text_marks_bad_names_red_new_ones_amber_and_units_blue_with_fixes() {
    let text = "When PT-10l is above 6 KPA for 5 min and PT-205 is running, raise an alarm on P-101. Also PT-103 and pt-101 a s";
    let read = kyubi_syntax::scan(&scan_pack(), &isa(), &labelled(), &settings(), text, 0);
    let found: Vec<(Severity, &str, Option<&str>)> = read
        .diagnostics
        .iter()
        .map(|d| {
            (
                d.severity,
                &text[d.span.start..d.span.end],
                d.fix.as_deref(),
            )
        })
        .collect();
    assert!(
        found.contains(&(Severity::Error, "PT-10l", Some("PT-101"))),
        "{found:?}"
    );
    assert!(
        found.contains(&(Severity::Error, "PT-103", Some("PT-101"))),
        "a typo of a real tag: {found:?}"
    );
    assert!(
        found.contains(&(Severity::Warning, "PT-205", None)),
        "{found:?}"
    );
    assert!(
        found.contains(&(Severity::Info, "KPA", Some("kPa"))),
        "{found:?}"
    );
    // P-101 is real; plain words, numbers and the one-letter words are not findings.
    assert_eq!(found.len(), 4, "{found:?}");
    // A name typed in another case is the name: no finding, the token in the site's own case.
    assert!(
        read.tokens
            .iter()
            .any(|t| t.text == "PT-101" && &text[t.span.start..t.span.end] == "pt-101")
    );
    assert_eq!(
        read.tokens
            .iter()
            .find(|t| t.text == "P-101")
            .unwrap()
            .meaning
            .as_deref(),
        Some("Pump 101, Packing 2")
    );
    // Completion of the word at the cursor, with what each name is.
    let typing = "how fast is pt-1";
    let next = kyubi_syntax::scan(
        &scan_pack(),
        &isa(),
        &labelled(),
        &settings(),
        typing,
        typing.len(),
    );
    let offered: Vec<(&str, &str)> = next
        .suggestions
        .iter()
        .map(|s| (s.insert.as_str(), s.label.as_str()))
        .collect();
    assert_eq!(
        offered,
        [
            ("PT-101", "Pressure, Pump 101 discharge · bar"),
            ("PT-102", "Pressure, Pump 102 discharge · bar")
        ]
    );
    let clean = kyubi_syntax::scan(
        &scan_pack(),
        &isa(),
        &labelled(),
        &settings(),
        "average pressure on PT-102 last shift",
        0,
    );
    assert!(clean.diagnostics.is_empty(), "{:?}", clean.diagnostics);
    // Hostile text is bounded here too.
    let huge = "PT-1 ".repeat(settings().text_bytes);
    assert_eq!(
        kyubi_syntax::scan(&scan_pack(), &isa(), &labelled(), &settings(), &huge, 3).work,
        0
    );
}

#[test]
fn a_naming_pattern_is_read_from_names_and_places_each_tag_that_fits() {
    use kyubi_syntax::pattern::{Misfit, Named, read};
    let mut names = Vec::new();
    for (area, machines) in [("PK1", 30), ("PK2", 25), ("UT1", 20)] {
        for m in 0..machines {
            let machine = format!("{}{}", ["P", "V", "M"][m % 3], 100 + m);
            for (signal, unit) in [("SPD", "rpm"), ("PRS", "bar")] {
                names.push((format!("DUB-{area}-{machine}-{signal}"), unit));
            }
        }
    }
    names.push(("FLOW_TOTAL_1".to_owned(), "m³"));
    let named: Vec<Named<'_>> = names
        .iter()
        .map(|(n, u)| Named {
            name: n,
            unit: Some(u),
        })
        .collect();
    let reading = read(&named, &settings()).unwrap();
    assert_eq!(reading.separator, "-");
    assert_eq!(reading.positions.len(), 4);
    assert_eq!(reading.positions[0].values.len(), 1);
    assert!(!reading.positions[1].typed && reading.positions[2].typed);
    assert_eq!(reading.positions[2].distinct, 30);
    let letters: Vec<&str> = reading.positions[2]
        .values
        .iter()
        .map(|v| v.value.as_str())
        .collect();
    assert_eq!(letters, ["P", "V", "M"], "most common first");
    assert_eq!(
        reading.positions[3]
            .values
            .iter()
            .find(|v| v.value == "SPD")
            .unwrap()
            .unit
            .as_deref(),
        Some("rpm")
    );
    let mut pattern = reading.proposed();
    for (at, role) in ["site", "area", "machine", "signal"].iter().enumerate() {
        pattern.positions[at].role = (*role).to_owned();
    }
    pattern.positions[0]
        .meanings
        .insert("DUB".into(), "Dublin".into());
    pattern.positions[2]
        .meanings
        .insert("P".into(), "Pump".into());
    pattern.positions[3]
        .meanings
        .insert("SPD".into(), "speed".into());
    pattern.check(&settings()).unwrap();
    let placed = pattern.place("DUB-PK2-P101-SPD").unwrap();
    let path: Vec<&str> = placed.iter().map(|(_, m)| m.as_str()).collect();
    assert_eq!(path, ["Dublin", "PK2", "Pump 101", "speed"]);
    assert_eq!(pattern.place("FLOW_TOTAL_1"), Err(Misfit::Parts(1)));
    assert_eq!(
        pattern.place("DUB-XX9-P101-SPD"),
        Err(Misfit::Unknown(2, "XX9".into()))
    );
    // Ignored positions are read but not placed.
    pattern.positions[0].role.clear();
    assert_eq!(pattern.place("DUB-PK2-P101-SPD").unwrap().len(), 3);
    pattern.positions[1]
        .meanings
        .insert("PK1".into(), "\u{7}".into());
    assert!(pattern.check(&settings()).is_err());
    assert!(
        read(
            &[Named {
                name: "plain",
                unit: None
            }],
            &settings()
        )
        .is_none()
    );
}

#[test]
fn every_shipped_grammar_reads_the_same_from_toml_and_from_strict_yaml() {
    let settings = settings();
    let limits = kyubi_strict::Limits::shipped();
    let mut read = 0;
    for file in std::fs::read_dir(packs()).unwrap() {
        let path = file.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let from_toml = Grammar::parse(&text, &settings).unwrap();
        let node = kyubi_strict::parse(&text, kyubi_strict::Format::Toml, limits).unwrap();
        let yaml = kyubi_strict::to_yaml(&node);
        let from_yaml = Grammar::parse_as(&yaml, kyubi_strict::Format::Yaml, &settings).unwrap();
        assert_eq!(from_toml, from_yaml, "{}", path.display());
        // And back to TOML from the YAML.
        let back = kyubi_strict::to_toml(
            &kyubi_strict::parse(&yaml, kyubi_strict::Format::Yaml, limits).unwrap(),
        )
        .unwrap();
        assert_eq!(
            Grammar::parse(&back, &settings).unwrap(),
            from_toml,
            "{}",
            path.display()
        );
        read += 1;
    }
    assert!(read >= 2);
    // A site's own grammar may be YAML: named finds it before a TOML of the same name.
    let dir = std::env::temp_dir().join(format!("kyubi-grammar-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let text = std::fs::read_to_string(packs().join("isa-5.1-tags.toml")).unwrap();
    let yaml = kyubi_strict::to_yaml(
        &kyubi_strict::parse(&text, kyubi_strict::Format::Toml, limits).unwrap(),
    );
    std::fs::write(
        dir.join("isa-5.1-tags.yaml"),
        yaml.replace("\"1.0.0\"", "\"2.0.0\""),
    )
    .unwrap();
    assert_eq!(
        Grammar::named(&dir, "isa-5.1-tags", &settings)
            .unwrap()
            .version,
        "2.0.0"
    );
    std::fs::write(dir.join("isa-5.1-tags.yaml"), "name: x\nname: y\n").unwrap();
    let error = Grammar::named(&dir, "isa-5.1-tags", &settings)
        .unwrap_err()
        .0;
    assert!(
        error.contains("line 2, column 1") && error.contains("written twice"),
        "{error}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
