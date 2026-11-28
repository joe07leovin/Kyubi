//! One PLC program file as a person reads it: the machines it describes (its function-block
//! instances), and every finding with a copy (a backup twin, `alarmFQ1Bkp`) shown once with its
//! copies named, searchable and paged. Pure, linear in the findings, bounded by the page asked.
use crate::Finding;
use std::collections::{BTreeMap, HashMap};

/// A finding shown once, with the subjects of its copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folded<'a> {
    /// The finding shown (the one without a copy ending when there is one).
    pub finding: &'a Finding,
    /// The subjects of its copies, in file order.
    pub copies: Vec<&'a str>,
}

/// The name without a copy ending (`alarmFQ1Bkp` → `alarmFQ1`), case ignored; the name itself
/// when it has none or is nothing but the ending.
fn base<'a>(subject: &'a str, suffixes: &[String]) -> (&'a str, bool) {
    for suffix in suffixes {
        let (n, s) = (subject.len(), suffix.len());
        if s > 0
            && n > s
            && subject.is_char_boundary(n - s)
            && subject[n - s..].eq_ignore_ascii_case(suffix)
        {
            return (&subject[..n - s], true);
        }
    }
    (subject, false)
}

/// Every finding once: a finding whose subject is another's with a copy ending, and whose kind
/// and value (its own name aside) are the same, is listed as that one's copy. File order kept.
pub fn fold<'a>(findings: &'a [Finding], suffixes: &[String]) -> Vec<Folded<'a>> {
    // What a finding says with the copy endings taken out (a backup's comment names itself),
    // the same on both sides; longest ending first.
    let mut endings: Vec<String> = suffixes
        .iter()
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase())
        .collect();
    endings.sort_by_key(|s| std::cmp::Reverse(s.len()));
    let said = |value: &str| {
        endings
            .iter()
            .fold(value.to_lowercase(), |v, e| v.replace(e.as_str(), ""))
    };
    let key =
        |f: &'a Finding, name: &str| (f.kind.as_str(), name.to_ascii_lowercase(), said(&f.value));
    let mut first: HashMap<(&str, String, String), usize> = HashMap::new();
    let mut out: Vec<Folded<'a>> = Vec::new();
    let mut waiting: BTreeMap<usize, Vec<&'a Finding>> = BTreeMap::new();
    // Originals first, so a copy listed before its original still folds into it.
    for f in findings {
        let (name, copy) = if f.item.is_some() {
            // Source identities outrank apparent backup-name patterns.
            (f.subject.as_str(), false)
        } else {
            base(&f.subject, suffixes)
        };
        if !copy {
            let k = key(f, name);
            let at = out.len();
            first.entry(k).or_insert(at);
            out.push(Folded {
                finding: f,
                copies: Vec::new(),
            });
        }
    }
    let mut orphans = Vec::new();
    for f in findings {
        let (name, copy) = if f.item.is_some() {
            // Source identities outrank apparent backup-name patterns.
            (f.subject.as_str(), false)
        } else {
            base(&f.subject, suffixes)
        };
        if copy {
            match first.get(&key(f, name)) {
                Some(&at) => waiting.entry(at).or_default().push(f),
                None => orphans.push(f),
            }
        }
    }
    for (at, copies) in waiting {
        if let Some(shown) = out.get_mut(at) {
            shown.copies = copies.into_iter().map(|c| c.subject.as_str()).collect();
        }
    }
    out.extend(orphans.into_iter().map(|f| Folded {
        finding: f,
        copies: Vec::new(),
    }));
    // Back in file order (by line, then as read).
    let order: HashMap<*const Finding, usize> = findings
        .iter()
        .enumerate()
        .map(|(i, f)| (std::ptr::from_ref(f), i))
        .collect();
    out.sort_by_key(|f| {
        order
            .get(&std::ptr::from_ref(f.finding))
            .copied()
            .unwrap_or(usize::MAX)
    });
    out
}

/// Whether a folded finding holds every word asked (in its subject, copies, value or place),
/// case ignored.
pub fn matches(folded: &Folded<'_>, words: &str) -> bool {
    let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
    let text = format!(
        "{} {} {} {} {}",
        folded.finding.subject,
        folded.copies.join(" "),
        folded.finding.kind,
        folded.finding.value,
        folded.finding.place
    )
    .to_lowercase();
    words.iter().all(|w| text.contains(w.as_str()))
}

/// One page of the folded findings matching `search`: the page, how many match, and where the
/// next page starts. `after` is the number of matching findings already shown.
pub fn page<'a>(
    folded: &[Folded<'a>],
    search: Option<&str>,
    after: usize,
    limit: usize,
) -> (Vec<Folded<'a>>, usize, Option<usize>) {
    let search = search.map(str::trim).filter(|s| !s.is_empty());
    let mut matching = 0;
    let mut shown = Vec::new();
    for f in folded {
        if search.is_some_and(|words| !matches(f, words)) {
            continue;
        }
        if matching >= after && shown.len() < limit {
            shown.push(f.clone());
        }
        matching += 1;
    }
    let next = (after + shown.len() < matching).then_some(after + shown.len());
    (shown, matching, next)
}

/// A machine a program describes: a function-block instance of a type that is a machine kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramMachine<'a> {
    /// The instance's name (`DRV_A1`).
    pub instance: &'a str,
    /// Its type in the file (`DriveStatusX`).
    pub fb_type: &'a str,
    /// Where it is declared (`DRIVES, line 12`).
    pub place: &'a str,
    /// Its line.
    pub line: u32,
}

/// The machines the program describes, once each (a copy folded away), in file order.
pub fn machines<'a>(folded: &[Folded<'a>]) -> Vec<ProgramMachine<'a>> {
    folded
        .iter()
        .filter(|f| f.finding.kind == "machine")
        .map(|f| ProgramMachine {
            instance: f.finding.subject.as_str(),
            fb_type: f.finding.value.as_str(),
            place: f.finding.place.as_str(),
            line: f.finding.page,
        })
        .collect()
}

/// The words a machine's instance name and a plant name have in common, as the plant names
/// them: `DRV_A1` and `DRV-A1` are one name. Letters and digits only, case ignored.
pub fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (plain(a), plain(b));
    !a.is_empty() && a == b
}

/// A name as [`same_name`] compares it: letters and digits only, lower case.
pub fn plain(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::Sure;

    fn f(kind: &str, subject: &str, value: &str, line: u32) -> Finding {
        Finding {
            relationship: None,
            item: None,
            other_item: None,
            status: None,
            frame: None,
            position: None,
            kind: kind.into(),
            subject: subject.into(),
            value: value.into(),
            page: line,
            place: format!("ALARMS, line {line}"),
            sure: Sure::High,
            how: "plcopen-tc6".into(),
        }
    }
    fn suffixes() -> Vec<String> {
        vec!["Bkp".into(), "_Bkp".into()]
    }

    #[test]
    fn a_backup_twin_is_shown_once_with_its_copy_named() {
        let all = vec![
            f("limit", "alarmFQ1Bkp", "= 16#0", 455),
            f("limit", "alarmFQ1", "= 16#0", 454),
            f("tag", "alarmFQ1", "WORD — alarm FQ1", 454),
            f("tag", "alarmFQ1Bkp", "WORD — alarm FQ1Bkp", 455),
            // Same name ending, other value: not a copy.
            f("limit", "trip_Bkp", "= 5", 9),
            f("limit", "trip", "= 4", 8),
        ];
        let folded = fold(&all, &suffixes());
        let limit = folded
            .iter()
            .find(|x| x.finding.kind == "limit" && x.finding.subject == "alarmFQ1")
            .unwrap();
        assert_eq!(limit.copies, vec!["alarmFQ1Bkp"]);
        let tag = folded.iter().find(|x| x.finding.kind == "tag").unwrap();
        assert_eq!(
            tag.copies,
            vec!["alarmFQ1Bkp"],
            "its own name in its comment is still a copy"
        );
        assert!(
            folded
                .iter()
                .any(|x| x.finding.subject == "trip_Bkp" && x.copies.is_empty())
        );
        assert_eq!(folded.len(), 4);
        // File order kept.
        assert_eq!(folded[0].finding.subject, "alarmFQ1");
    }

    #[test]
    fn search_and_pages_count_what_matches() {
        let all: Vec<Finding> = (0..2_500)
            .flat_map(|i| {
                [
                    f("limit", &format!("lim{i}"), "= 1", i),
                    f("limit", &format!("lim{i}Bkp"), "= 1", i),
                ]
            })
            .collect();
        let folded = fold(&all, &suffixes());
        assert_eq!(folded.len(), 2_500);
        let (shown, matching, next) = page(&folded, None, 0, 50);
        assert_eq!((shown.len(), matching, next), (50, 2_500, Some(50)));
        let (shown, matching, next) = page(&folded, Some("LIM24"), 0, 50);
        // lim24 and lim240..lim249 and lim2400..lim2499.
        assert_eq!((shown.len(), matching), (50, 111));
        let (last, _, end) = page(&folded, Some("lim24"), next.unwrap_or(0) + 50, 50);
        assert_eq!((last.len(), end), (11, None));
        // A copy's name finds its original.
        let (hit, matching, _) = page(&folded, Some("lim7Bkp"), 0, 10);
        assert_eq!((hit[0].finding.subject.as_str(), matching), ("lim7", 1));
    }

    #[test]
    fn machines_are_the_instances_once_and_names_match_as_the_plant_writes_them() {
        let all = vec![
            f("machine", "DRV_A1", "DriveStatusX", 12),
            f("machine", "DRV_A1Bkp", "DriveStatusX", 13),
            f("tag", "DRV_A1", "DriveStatusX", 12),
        ];
        let folded = fold(&all, &suffixes());
        let m = machines(&folded);
        assert_eq!(m.len(), 1);
        assert_eq!(
            (m[0].instance, m[0].fb_type, m[0].line),
            ("DRV_A1", "DriveStatusX", 12)
        );
        assert!(same_name("DRV_A1", "drv-a1"));
        assert!(!same_name("DRV_A1", "DRV_A12"));
        assert!(!same_name("--", "__"));
    }

    #[test]
    fn hostile_names_never_panic() {
        let all = vec![
            f("tag", "Bkp", "x", 1),
            f("tag", "ébkp", "x", 2),
            f("tag", "", "", 0),
            f("tag", "aé", "y", 3),
        ];
        let folded = fold(&all, &["kp".into(), "é".into(), String::new()]);
        assert_eq!(
            folded.len(),
            4 - folded.iter().map(|x| x.copies.len()).sum::<usize>()
        );
    }
}
