//! The simulated plant's PLC program (EXAMPLE, synthetic): a program export that describes the
//! simulated machines, with an alarm table where every alarm word has a backup twin, as a real
//! export often has. Fixture words only; read by no reader, folded here as the engine folds.
use kyubi_engine_api::*;

/// The program's version (EXAMPLE).
pub(crate) const VERSION: &str = "9c3e5a7b1d2f4e6a8c0b2d4f6a8c0e2b4d6f8a0c2e4b6d8f0a2c4e6b8d0f2a4c";
/// Its name.
pub(crate) const NAME: &str = "LINE-A-program.xml";
/// The reader that read it.
const READER: &str = "plcopen-tc6";
/// Alarm words in the alarm table, each with a backup twin.
const ALARMS: u32 = 2_500;
/// What a copy's name ends with.
const COPY: &str = "Bkp";

/// The function-block instances: instance, type, POU, line, the tags it declares.
const INSTANCES: [(&str, &str, &str, u32, &[&str]); 4] = [
    (
        "PRESS_1",
        "PressCtrlX",
        "PRESSES",
        12,
        &["temperature", "pressure"],
    ),
    ("FEED_PUMP", "PumpCtrlX", "PUMPS", 7, &["flow"]),
    (
        "OIL_TANK",
        "TankLevelX",
        "TANKS",
        3,
        &["level", "temperature"],
    ),
    ("FPR_A3", "FilterSeqX", "FILTER", 3, &["cycle"]),
];

fn finding(kind: &str, subject: &str, value: &str, pou: &str, line: u32) -> DocumentFindingView {
    DocumentFindingView {
        item: None,
        other_item: None,
        status: None,
        relationship: None,
        kind: kind.into(),
        subject: subject.into(),
        value: value.into(),
        page: line,
        place: format!("{pou}, line {line}"),
        sure: "high".into(),
        how: READER.into(),
    }
}

/// Every finding of the program, in file order.
pub(crate) fn findings() -> Vec<DocumentFindingView> {
    let mut out = Vec::new();
    for (instance, ty, pou, line, tags) in INSTANCES {
        out.push(finding("machine", instance, ty, pou, line));
        for (i, tag) in tags.iter().enumerate() {
            let at = line + 1 + u32::try_from(i).unwrap_or(0);
            out.push(finding(
                "tag",
                &format!("{instance}.{tag}"),
                "REAL",
                pou,
                at,
            ));
        }
    }
    out.push(finding("limit", "PRESS_1.tempMax", "= 180", "PRESSES", 20));
    out.push(finding(
        "limit",
        "PRESS_1.tempMaxBkp",
        "= 180",
        "PRESSES",
        21,
    ));
    for i in 0..ALARMS {
        let line = 400 + 2 * i;
        out.push(finding(
            "tag",
            &format!("alarmQ{i}"),
            &format!("WORD — alarm Q{i}"),
            "ALARMS",
            line,
        ));
        out.push(finding(
            "tag",
            &format!("alarmQ{i}{COPY}"),
            &format!("WORD — alarm Q{i}{COPY}"),
            "ALARMS",
            line + 1,
        ));
    }
    out
}

/// The program as a file a person reads: its machines matched to the simulated plant's, and a
/// page of its findings with each backup twin folded into its original.
pub(crate) fn file(
    document: DocumentView,
    search: Option<&str>,
    after: u64,
    limit: usize,
    plant: impl Fn(&str) -> Option<(PlantNode, Vec<String>)>,
) -> DocumentFileView {
    let all = findings();
    let mut folded: Vec<FoldedFindingView> = Vec::new();
    for f in &all {
        match f.subject.strip_suffix(COPY) {
            Some(base) => {
                if let Some(original) = folded
                    .iter_mut()
                    .find(|x| x.finding.subject == base && x.finding.kind == f.kind)
                {
                    original.copies.push(f.subject.clone());
                }
            }
            None => folded.push(FoldedFindingView {
                finding: f.clone(),
                copies: Vec::new(),
            }),
        }
    }
    let words: Vec<String> = search
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_lowercase)
        .collect();
    let matching: Vec<&FoldedFindingView> = folded
        .iter()
        .filter(|x| {
            let text = format!(
                "{} {} {} {} {}",
                x.finding.subject,
                x.copies.join(" "),
                x.finding.kind,
                x.finding.value,
                x.finding.place
            )
            .to_lowercase();
            words.iter().all(|w| text.contains(w.as_str()))
        })
        .collect();
    let start = usize::try_from(after)
        .unwrap_or(usize::MAX)
        .min(matching.len());
    let page: Vec<FoldedFindingView> = matching
        .iter()
        .skip(start)
        .take(limit)
        .map(|x| (*x).clone())
        .collect();
    let next = (start + page.len() < matching.len()).then_some((start + page.len()) as u64);
    let plain = |s: &str| {
        s.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect::<String>()
    };
    let machines = INSTANCES
        .iter()
        .take(limit)
        .map(|(instance, ty, pou, line, said)| {
            let (machine, tags) = plant(instance).map_or((None, Vec::new()), |(n, t)| (Some(n), t));
            // A live tag the file names: its signal is one the instance declares.
            let explained: Vec<String> = tags
                .iter()
                .filter(|t| said.iter().any(|s| plain(t).ends_with(&plain(s))))
                .cloned()
                .collect();
            ProgramMachineView {
                instance: (*instance).into(),
                fb_type: (*ty).into(),
                place: format!("{pou}, line {line}"),
                line: *line,
                machine,
                explained: explained.len() as u64,
                tags_total: tags.len() as u64,
                tags: explained.into_iter().take(limit).collect(),
            }
        })
        .collect();
    DocumentFileView {
        drawing_matches: Vec::new(),
        more_drawings: None,
        total: all.len() as u64,
        folded: folded.len() as u64,
        matching: matching.len() as u64,
        next,
        findings: page,
        machines,
        machines_not_shown: INSTANCES.len().saturating_sub(limit) as u64,
        reader: READER.into(),
        document,
    }
}
