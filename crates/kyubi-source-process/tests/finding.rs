//! Safety rules of asking, enforced in shared code for every reader package. These
//! fail if a rule breaks: approval first, never-ask wins, pace on every path, stop
//! within one interval, a sealed record before every question.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use async_trait::async_trait;
use kyubi_config::finding::{Policy, Range, Setting, Signature};
use kyubi_core::{
    adapter_source::SourceFailure,
    finding::{Answer, Finder, FindingDeclaration, Way},
};
use kyubi_source_process::finding::{Event, Journal, ask, records};
use std::{
    net::IpAddr,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::Instant;

const EVERY: u64 = 1000;
const WAIT: u64 = 500;
fn limit() -> std::num::NonZeroUsize {
    std::num::NonZeroUsize::new(1 << 20).unwrap()
}
fn policy() -> Policy {
    toml::from_str(kyubi_config::finding::DEFAULTS).unwrap()
}
fn signed(by: &str) -> Signature {
    Signature {
        by: by.into(),
        at_ms: 1,
    }
}
fn approved(range: &str) -> Arc<Mutex<Setting>> {
    let mut setting = Setting::default();
    let range = Range::parse(range).unwrap();
    let digest = setting.review(&policy(), range, EVERY, WAIT).unwrap();
    setting
        .approve(&policy(), (range, EVERY, WAIT), &digest, signed("Ann"))
        .unwrap();
    Arc::new(Mutex::new(setting))
}

#[derive(Clone, Copy)]
enum Behaviour {
    Answer,
    Silent,
    Fail,
    Hang,
    Slow(u64),
}
struct Fake {
    declared: FindingDeclaration,
    calls: Arc<Mutex<Vec<(IpAddr, Instant)>>>,
    journal: PathBuf,
    behaviour: fn(IpAddr) -> Behaviour,
}
#[async_trait]
impl Finder for Fake {
    async fn declare(&mut self) -> Result<FindingDeclaration, SourceFailure> {
        Ok(self.declared.clone())
    }
    async fn listen(&mut self, _: u64, _: usize) -> Result<Vec<Answer>, SourceFailure> {
        Ok(vec![])
    }
    async fn ask(
        &mut self,
        address: IpAddr,
        wait_ms: u64,
    ) -> Result<Option<Answer>, SourceFailure> {
        // The sealed record of this exact question must already be on disk.
        let entries = records(&self.journal, limit()).unwrap();
        let last = entries
            .last()
            .expect("question sent without a sealed record");
        assert_eq!((last.kind.as_str(), last.address), ("question", address));
        assert_eq!(wait_ms, WAIT);
        self.calls.lock().unwrap().push((address, Instant::now()));
        let answer = Some(Answer {
            address,
            what: "fixture".into(),
            fits: "test".into(),
        });
        match (self.behaviour)(address) {
            Behaviour::Answer => Ok(answer),
            Behaviour::Silent => Ok(None),
            Behaviour::Fail => Err(SourceFailure::Unreachable),
            Behaviour::Hang => {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                Ok(answer)
            }
            Behaviour::Slow(ms) => {
                tokio::time::sleep(Duration::from_millis(ms)).await;
                Ok(answer)
            }
        }
    }
}
fn asks() -> FindingDeclaration {
    FindingDeclaration {
        listen: None,
        ask: Some(Way {
            how: "one read-only greeting".into(),
        }),
    }
}
struct Run {
    calls: Arc<Mutex<Vec<(IpAddr, Instant)>>>,
    events: Vec<Event>,
    result: Result<kyubi_source_process::finding::Summary, String>,
    journal: PathBuf,
    _dir: tempfile::TempDir,
}
async fn run(
    setting: Arc<Mutex<Setting>>,
    declared: FindingDeclaration,
    behaviour: fn(IpAddr) -> Behaviour,
) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("questions.jsonl");
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut fake = Fake {
        declared,
        calls: calls.clone(),
        journal: path.clone(),
        behaviour,
    };
    let mut journal = Journal::open(&path, limit()).unwrap();
    let mut events = Vec::new();
    let result = ask(
        "reader",
        &mut || setting.lock().unwrap().gate(&policy()),
        &mut fake,
        &mut journal,
        &|| 0,
        &mut |e| events.push(e.clone()),
    )
    .await;
    Run {
        calls,
        events,
        result,
        journal: path,
        _dir: dir,
    }
}
fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

#[tokio::test(start_paused = true)]
async fn no_question_leaves_before_an_approved_range_exists() {
    let none = run(Arc::new(Mutex::new(Setting::default())), asks(), |_| {
        Behaviour::Answer
    })
    .await;
    assert!(none.result.unwrap_err().contains("No signed approval"));
    assert!(none.calls.lock().unwrap().is_empty());
    assert!(records(&none.journal, limit()).unwrap().is_empty());
    // An edited (unsealed) approval is no approval.
    let setting = approved("10.0.0.1-10.0.0.3");
    setting.lock().unwrap().approval.as_mut().unwrap().every_ms = 1000 / 4 * 5;
    let tampered = run(setting, asks(), |_| Behaviour::Answer).await;
    assert!(tampered.result.unwrap_err().contains("seal"));
    assert!(tampered.calls.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_reader_without_the_asking_capability_finds_nothing() {
    let r = run(
        approved("10.0.0.1-10.0.0.3"),
        FindingDeclaration::default(),
        |_| Behaviour::Answer,
    )
    .await;
    assert!(r.result.unwrap_err().contains("does not declare asking"));
    assert!(r.calls.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn never_ask_address_gets_no_question_even_when_added_mid_run() {
    let setting = approved("10.0.0.1-10.0.0.6");
    let p = policy();
    setting
        .lock()
        .unwrap()
        .never_add(
            &p,
            Range::parse("10.0.0.3").unwrap(),
            "fragile".into(),
            signed("Bo"),
        )
        .unwrap();
    let later = setting.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        later
            .lock()
            .unwrap()
            .never_add(
                &policy(),
                Range::parse("10.0.0.5").unwrap(),
                String::new(),
                signed("Bo"),
            )
            .unwrap();
    });
    let r = run(setting, asks(), |_| Behaviour::Answer).await;
    let asked: Vec<_> = r.calls.lock().unwrap().iter().map(|c| c.0).collect();
    assert_eq!(
        asked,
        ["10.0.0.1", "10.0.0.2", "10.0.0.4", "10.0.0.6"].map(ip)
    );
    let skipped: Vec<_> = r
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Skipped { address, .. } => Some(*address),
            _ => None,
        })
        .collect();
    assert_eq!(skipped, [ip("10.0.0.3"), ip("10.0.0.5")]);
    assert!(
        records(&r.journal, limit())
            .unwrap()
            .iter()
            .all(|e| e.address != ip("10.0.0.3") && e.address != ip("10.0.0.5"))
    );
    // And an approval that overlaps the list cannot be signed at all.
    let mut fresh = Setting::default();
    fresh
        .never_add(
            &p,
            Range::parse("10.0.0.3").unwrap(),
            String::new(),
            signed("Bo"),
        )
        .unwrap();
    let refused = fresh
        .review(&p, Range::parse("10.0.0.1-10.0.0.6").unwrap(), EVERY, WAIT)
        .unwrap_err();
    assert!(refused.contains("at 10.0.0.3"), "{refused}");
}

#[tokio::test(start_paused = true)]
async fn question_count_never_exceeds_the_pace_on_any_error_path() {
    let start = Instant::now();
    let r = run(approved("10.0.0.1-10.0.0.20"), asks(), |a| {
        match a
            .to_string()
            .rsplit('.')
            .next()
            .unwrap()
            .parse::<u8>()
            .unwrap()
            % 5
        {
            0 => Behaviour::Answer,
            1 => Behaviour::Fail,
            2 => Behaviour::Hang,
            3 => Behaviour::Silent,
            _ => Behaviour::Slow(WAIT * 3),
        }
    })
    .await;
    let summary = r.result.unwrap();
    let calls = r.calls.lock().unwrap().clone();
    assert_eq!(summary.questions, 20);
    assert_eq!(calls.len(), 20, "one question per address, no retries");
    let mut unique: Vec<_> = calls.iter().map(|c| c.0).collect();
    unique.dedup();
    assert_eq!(unique.len(), 20);
    for pair in calls.windows(2) {
        assert!(
            pair[1].1 - pair[0].1 >= Duration::from_millis(EVERY),
            "two questions closer than the approved pace"
        );
    }
    // Over the whole run: count <= elapsed / pace + 1.
    let elapsed = calls.last().unwrap().1 - start;
    assert!(calls.len() as u128 <= elapsed.as_millis() / u128::from(EVERY) + 1);
}

#[tokio::test(start_paused = true)]
async fn stop_ends_asking_within_one_interval() {
    let setting = approved("10.0.0.1-10.0.0.50");
    let stopper = setting.clone();
    let stopped_at = Arc::new(Mutex::new(None));
    let mark = stopped_at.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(EVERY * 3 + 400)).await;
        stopper.lock().unwrap().stop(signed("Cy")).unwrap();
        *mark.lock().unwrap() = Some(Instant::now());
    });
    let r = run(setting, asks(), |_| Behaviour::Slow(WAIT)).await;
    let ended = Instant::now();
    let stopped = stopped_at.lock().unwrap().unwrap();
    let summary = r.result.unwrap();
    assert!(summary.stopped.is_some());
    assert!(
        ended - stopped <= Duration::from_millis(EVERY),
        "stop took longer than one interval"
    );
    assert!(r.calls.lock().unwrap().iter().all(|c| c.1 <= stopped));
    assert_eq!(summary.questions, 4);
}

#[tokio::test(start_paused = true)]
async fn every_question_has_its_sealed_record_written_before_it_is_sent() {
    let r = run(approved("10.0.0.1-10.0.0.8"), asks(), |a| {
        if a == ip("10.0.0.4") {
            Behaviour::Fail
        } else {
            Behaviour::Answer
        }
    })
    .await;
    let summary = r.result.unwrap();
    let entries = records(&r.journal, limit()).unwrap();
    let questions: Vec<_> = entries.iter().filter(|e| e.kind == "question").collect();
    assert_eq!(questions.len() as u64, summary.questions);
    assert_eq!(questions.len(), r.calls.lock().unwrap().len());
    // Each question is followed by its outcome; the chain verifies end to end.
    for pair in entries.chunks(2) {
        assert_eq!(
            (pair[0].kind.as_str(), pair[1].kind.as_str()),
            ("question", "outcome")
        );
        assert_eq!(pair[0].address, pair[1].address);
    }
    assert!(entries[7].outcome.contains("failed"));
    // A damaged record is refused, so asking cannot continue on it.
    let text = std::fs::read_to_string(&r.journal).unwrap();
    std::fs::write(&r.journal, text.replacen("10.0.0.2", "10.0.0.9", 1)).unwrap();
    assert!(Journal::open(&r.journal, limit()).is_err());
}
