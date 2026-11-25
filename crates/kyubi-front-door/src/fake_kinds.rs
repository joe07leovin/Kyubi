//! The simulated plant's kind proposals (EXAMPLE): the press typed by the PLC program, the feed
//! pump by its measures, the oil tank undecided; a kind set or declined by a person.
use kyubi_engine_api::*;
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// The kinds a simulated machine can be given.
pub(crate) const KINDS: [&str; 5] = ["press", "pump", "tank", "vessel", "hydraulic unit"];

fn score(kind: &str, percent: u8, reasons: &[&str]) -> KindScoreView {
    KindScoreView {
        kind: kind.into(),
        percent,
        reasons: reasons.iter().map(|r| (*r).to_owned()).collect(),
    }
}

/// Every simulated machine's proposal: machine id, proposal.
fn all() -> Result<Vec<KindProposalView>, Error> {
    let node = |id: &str| -> Result<PlantNode, Error> {
        crate::fake_links::plant_node(id).ok_or(Error::NotFound)
    };
    Ok(vec![
        KindProposalView {
            machine: node("machine")?,
            now: None,
            best: Some(score(
                "press",
                92,
                &[
                    "LINE-A-program.xml types it PressCtrlX (PRESSES, line 12)",
                    "it has temperature and pressure",
                ],
            )),
            runner_up: Some(score("hydraulic unit", 41, &["it has pressure"])),
            won_by: Some("documents".into()),
            overruled: vec!["its name press-1 reads as a pump".into()],
            would_decide: None,
        },
        KindProposalView {
            machine: node("feed-pump")?,
            now: None,
            best: Some(score(
                "pump",
                85,
                &[
                    "it has flow and pressure",
                    "its name feed-pump reads as a pump",
                ],
            )),
            runner_up: Some(score("tank", 22, &["it has no level a tank must have"])),
            won_by: Some("measures".into()),
            overruled: vec![],
            would_decide: None,
        },
        KindProposalView {
            machine: node("oil-tank")?,
            now: None,
            best: None,
            runner_up: Some(score("tank", 52, &["it has temperature"])),
            won_by: None,
            overruled: vec![],
            would_decide: Some("tank or vessel: a level signal would decide it".into()),
        },
    ])
}

/// What waits: proposals for machines without that kind and not declined; then the undecided.
pub(crate) fn view(
    kinds: &BTreeMap<String, String>,
    declined: &BTreeSet<String>,
    mapping: Digest,
    limit: usize,
) -> Result<KindProposalsView, Error> {
    let mut proposed = Vec::new();
    let mut undecided = Vec::new();
    for mut p in all()? {
        let id = p.machine.id.as_str().to_owned();
        p.now = kinds.get(&id).cloned();
        match &p.best {
            Some(best)
                if p.now.as_deref() != Some(best.kind.as_str()) && !declined.contains(&id) =>
            {
                proposed.push(p);
            }
            None if p.now.is_none() => undecided.push(p),
            _ => {}
        }
    }
    Ok(KindProposalsView {
        total: proposed.len() as u64,
        undecided: undecided.len() as u64,
        items: proposed.into_iter().chain(undecided).take(limit).collect(),
        view: mapping,
        digest: digest(kinds, declined),
    })
}

pub(crate) fn digest(kinds: &BTreeMap<String, String>, declined: &BTreeSet<String>) -> Digest {
    let text = format!("kinds {kinds:?} {declined:?}");
    Digest(kyubi_core::Hash32::from_bytes(
        Sha256::digest(text.as_bytes()).into(),
    ))
}
