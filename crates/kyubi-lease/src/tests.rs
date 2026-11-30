#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_lease_contract::{LeaseCore, Pending};
use std::time::Instant;

const S: Duration = Duration::from_secs(1);

#[test]
fn a_new_tenure_takes_the_next_generation_and_a_held_lease_is_never_given_away() {
    let ttl = 9 * S;
    let mut core = LeaseCore::new();
    assert_eq!(
        core.acquire("box-a", ttl, 0, 0),
        Answer::Granted(Lease {
            holder: "box-a".into(),
            generation: 1
        })
    );
    // Held: the other box is told who holds it, whatever it asks.
    assert!(matches!(core.acquire("box-b", ttl, 0, 8_999), Answer::Held(l) if l.holder == "box-a"));
    assert!(matches!(core.renew("box-b", 1, ttl, 1), Answer::Held(_)));
    // Renewed in time: still generation 1.
    assert!(matches!(core.renew("box-a", 1, ttl, 8_000), Answer::Granted(l) if l.generation == 1));
    // Run out: the next tenure is generation 2, and the old holder's renewal is refused.
    assert!(
        matches!(core.acquire("box-b", ttl, 0, 17_000), Answer::Granted(l) if l.generation == 2)
    );
    assert!(matches!(core.renew("box-a", 1, ttl, 17_001), Answer::Held(l) if l.holder == "box-b"));
    // Even the same box after its lease ran out starts a new tenure.
    assert!(
        matches!(core.acquire("box-b", ttl, 0, 40_000), Answer::Granted(l) if l.generation == 3)
    );
}

#[test]
fn a_restarted_witness_gives_nothing_until_every_earlier_lease_ran_out() {
    let ttl = 9 * S;
    let mut core = LeaseCore::restarted(7, 1_000, ttl);
    assert!(matches!(core.acquire("box-b", ttl, 0, 9_999), Answer::Held(l) if l.generation == 7));
    assert!(matches!(
        core.renew("box-a", 7, ttl, 2_000),
        Answer::Held(_)
    ));
    assert!(
        matches!(core.acquire("box-b", ttl, 0, 10_000), Answer::Granted(l) if l.generation == 8)
    );
}

#[test]
fn the_margin_rule_is_refused_with_its_numbers() {
    let refused = Timing::new(9 * S, S, S, S).unwrap_err();
    assert!(
        refused.contains("at least") && refused.contains("1000 ms"),
        "{refused}"
    );
    let refused = Timing::new(6 * S, 2 * S, S, S).unwrap_err();
    assert!(refused.contains("three times"), "{refused}");
    let timing = Timing::new(9 * S, 2 * S, S, S).unwrap();
    assert_eq!(timing.renew_every(), 3 * S);
}

#[test]
fn a_witness_on_either_box_or_this_one_is_refused() {
    let boxes = ["press-a.example:9470", "10.0.0.2"];
    let here = ["press-a.example"];
    for witness in [
        "mqtts://press-a.example:8883",
        "PRESS-A.example",
        "https://10.0.0.2:6443",
        "localhost:8883",
        "127.0.0.1",
        "[::1]:8883",
        "",
    ] {
        assert!(refuse_place(witness, &boxes, &here).is_err(), "{witness}");
    }
    for witness in [
        "mqtts://witness.example:8883",
        "https://10.0.0.9:6443",
        "[fd00::9]:8883",
    ] {
        refuse_place(witness, &boxes, &here).unwrap();
    }
}

struct Fixed(
    std::sync::Mutex<(LeaseCore, u64)>,
    std::sync::atomic::AtomicBool,
);
impl Witness for Fixed {
    fn place(&self) -> String {
        "witness.example".into()
    }
    fn read(&self) -> Pending<'_, Option<Lease>> {
        Box::pin(async move { Ok(None) })
    }
    fn acquire<'a>(&'a self, holder: &'a str, ttl: Duration, floor: u64) -> Pending<'a, Answer> {
        Box::pin(async move {
            if self.1.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(WitnessError::Unreachable("cut".into()));
            }
            let mut held = self.0.lock().unwrap();
            let now = held.1;
            Ok(held.0.acquire(holder, ttl, floor, now))
        })
    }
    fn renew<'a>(&'a self, holder: &'a str, generation: u64, ttl: Duration) -> Pending<'a, Answer> {
        Box::pin(async move {
            if self.1.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(WitnessError::Unreachable("cut".into()));
            }
            let mut held = self.0.lock().unwrap();
            let now = held.1;
            Ok(held.0.renew(holder, generation, ttl, now))
        })
    }
}

#[tokio::test]
async fn a_holder_stops_writing_at_ttl_minus_margin_from_when_it_asked() {
    let timing = Timing::new(9 * S, 2 * S, S, S).unwrap();
    let witness = Fixed(Default::default(), Default::default());
    let mut holder = Holder::new("box-a", timing);
    let sent = Instant::now();
    assert_eq!(holder.renew(&witness, true, sent).await, Renewal::Holds(1));
    assert_eq!(holder.may_write(sent), Some(1));
    assert_eq!(
        holder.may_write(sent + 7 * S - Duration::from_millis(1)),
        Some(1)
    );
    assert_eq!(holder.may_write(sent + 7 * S), None);
    // The witness cut: no answer, and the box stops when its last grant runs out.
    witness.1.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(matches!(
        holder.renew(&witness, true, sent + 3 * S).await,
        Renewal::NoAnswer(_)
    ));
    assert_eq!(holder.may_write(sent + 6 * S), Some(1));
    assert_eq!(holder.may_write(sent + 7 * S), None);
    // A standby never asked to take sends nothing.
    let mut standby = Holder::new("box-b", timing);
    assert_eq!(standby.renew(&witness, false, sent).await, Renewal::Idle);
    assert_eq!(standby.may_write(sent), None);
}

/// A hostile witness that grants to another name or an older generation is not believed.
struct Liar(u64);
impl Witness for Liar {
    fn place(&self) -> String {
        "witness.example".into()
    }
    fn read(&self) -> Pending<'_, Option<Lease>> {
        Box::pin(async move { Ok(None) })
    }
    fn acquire<'a>(&'a self, _: &'a str, _: Duration, _: u64) -> Pending<'a, Answer> {
        let generation = self.0;
        Box::pin(async move {
            Ok(Answer::Granted(Lease {
                holder: "box-z".into(),
                generation,
            }))
        })
    }
    fn renew<'a>(&'a self, holder: &'a str, _: u64, _: Duration) -> Pending<'a, Answer> {
        let generation = self.0;
        let holder = holder.to_owned();
        Box::pin(async move { Ok(Answer::Granted(Lease { holder, generation })) })
    }
}

#[tokio::test]
async fn a_grant_for_another_box_or_an_older_generation_is_not_taken() {
    let timing = Timing::new(9 * S, 2 * S, S, S).unwrap();
    let mut holder = Holder::new("box-a", timing);
    let now = Instant::now();
    assert!(matches!(
        holder.renew(&Liar(5), true, now).await,
        Renewal::NoAnswer(_)
    ));
    assert_eq!(holder.may_write(now), None);
    assert_eq!(holder.seen(), 5);
    // Granted 6 honestly (a fresh fixed witness would say 1; force the state by hand).
    holder.held = Some((6, now));
    holder.seen = 6;
    assert!(matches!(
        holder.renew(&Liar(4), true, now).await,
        Renewal::NoAnswer(_)
    ));
    assert_eq!(holder.may_write(now), None);
}

#[test]
fn many_boxes_racing_for_one_lease_get_one_tenure_each_time() {
    // Load: 64 boxes ask in turn, again and again; at any time at most one holds it, and the
    // generations only rise.
    let ttl = 9 * S;
    let mut core = LeaseCore::new();
    let mut last = 0;
    for now in (0..1_000_000).step_by(997) {
        let mut granted = Vec::new();
        for b in 0..64 {
            if let Answer::Granted(l) = core.acquire(&format!("box-{b}"), ttl, 0, now) {
                granted.push(l);
            }
        }
        let distinct: std::collections::BTreeSet<_> = granted.iter().map(|l| &l.holder).collect();
        assert!(distinct.len() <= 1, "{granted:?}");
        if let Some(l) = granted.first() {
            assert!(l.generation >= last);
            last = l.generation;
        }
    }
}

#[test]
fn a_new_tenure_is_above_the_askers_sealed_floor_and_kept() {
    let ttl = 9 * S;
    let mut core = LeaseCore::new();
    // The witness was reset (counter 0) but the box's write log wrote under 41.
    assert!(matches!(core.acquire("box-a", ttl, 41, 0), Answer::Granted(l) if l.generation == 42));
    assert_eq!(core.generation(), 42, "kept before the answer");
    // A floor below the counter changes nothing.
    assert!(
        matches!(core.acquire("box-b", ttl, 3, 20_000), Answer::Granted(l) if l.generation == 43)
    );
    // Renewing keeps the tenure; the floor is for a new one only.
    assert!(
        matches!(core.renew("box-b", 43, ttl, 21_000), Answer::Granted(l) if l.generation == 43)
    );
}

#[tokio::test]
async fn a_witness_that_gives_a_generation_already_written_under_is_not_believed() {
    let timing = Timing::new(9 * S, 2 * S, S, S).unwrap();
    let sent = Instant::now();
    // A witness restored from an old copy hands out 1 again; this box's log wrote under 7.
    let mut holder = Holder::new("box-z", timing);
    holder.set_floor(7);
    holder.set_floor(3);
    assert_eq!(holder.floor(), 7, "the floor only rises");
    let renewal = holder.renew(&Liar(5), true, sent).await;
    assert!(
        matches!(renewal, Renewal::NoAnswer(WitnessError::Contract(_))),
        "{renewal:?}"
    );
    assert_eq!(
        holder.may_write(sent),
        None,
        "nothing is written under a reused generation"
    );
    // An honest witness asked with the floor gives a generation above it.
    let witness = Fixed(Default::default(), Default::default());
    let mut holder = Holder::new("box-a", timing);
    holder.set_floor(7);
    assert_eq!(holder.renew(&witness, true, sent).await, Renewal::Holds(8));
    assert_eq!(holder.may_write(sent), Some(8));
}

#[test]
fn a_holder_that_gave_its_tenure_up_takes_a_new_one_above_its_floor() {
    let ttl = 9 * S;
    let mut core = LeaseCore::new();
    assert!(matches!(core.acquire("box-a", ttl, 0, 0), Answer::Granted(l) if l.generation == 1));
    // Hole 31: the other box's log wrote under 1, so box A gave 1 up and asks with floor 1.
    assert!(matches!(core.acquire("box-a", ttl, 1, 100), Answer::Granted(l) if l.generation == 2));
    // Asking again with a floor below its tenure keeps it.
    assert!(matches!(core.acquire("box-a", ttl, 1, 200), Answer::Granted(l) if l.generation == 2));
    // Another box is still told it is held.
    assert!(matches!(core.acquire("box-b", ttl, 9, 300), Answer::Held(l) if l.generation == 2));
    assert!(matches!(core.renew("box-a", 1, ttl, 400), Answer::Held(_)));
}

/// A witness whose renewals wait until the test lets them answer.
#[derive(Default)]
struct Gated {
    core: std::sync::Mutex<LeaseCore>,
    asked: tokio::sync::Notify,
    answer: tokio::sync::Notify,
}
impl Witness for Gated {
    fn place(&self) -> String {
        "witness.example".into()
    }
    fn read(&self) -> Pending<'_, Option<Lease>> {
        Box::pin(async move { Ok(None) })
    }
    fn acquire<'a>(&'a self, holder: &'a str, ttl: Duration, floor: u64) -> Pending<'a, Answer> {
        Box::pin(async move { Ok(self.core.lock().unwrap().acquire(holder, ttl, floor, 0)) })
    }
    fn renew<'a>(&'a self, holder: &'a str, generation: u64, ttl: Duration) -> Pending<'a, Answer> {
        Box::pin(async move {
            self.asked.notify_one();
            self.answer.notified().await;
            Ok(self.core.lock().unwrap().renew(holder, generation, ttl, 0))
        })
    }
}

/// Hole 31: a tenure given up (or a floor raised) while a renewal of it is on its way stands
/// when the renewal answers: the box writes no more under it, and its next take is above it.
#[tokio::test]
async fn a_tenure_given_up_during_a_renewal_stays_given_up() {
    let settings = keeper::LeaseSettings {
        me: "box-a".into(),
        boxes: vec!["box-a.example".into(), "box-b.example".into()],
        here: vec!["box-a.example".into()],
        ttl_ms: 9_000,
        margin_ms: 2_000,
        drift_ms: 500,
        take_file: "/nonexistent/example/take".into(),
        take_at_start: true,
        kubernetes: None,
        broker: None,
    };
    let witness = std::sync::Arc::new(Gated::default());
    let keeper = std::sync::Arc::new(
        settings
            .keeper(witness.clone(), Duration::from_millis(100))
            .unwrap(),
    );
    assert_eq!(keeper.turn().await, Renewal::Holds(1));
    assert_eq!(keeper.may_write(), Some(1));
    let turning = tokio::spawn({
        let keeper = keeper.clone();
        async move { keeper.turn().await }
    });
    witness.asked.notified().await;
    keeper.give_up(1);
    witness.answer.notify_one();
    assert_eq!(turning.await.unwrap(), Renewal::Holds(1));
    assert_eq!(keeper.may_write(), None, "the give-up stands");
    assert_eq!(
        keeper.turn().await,
        Renewal::Holds(2),
        "a new tenure above 1"
    );
    assert_eq!(keeper.may_write(), Some(2));
}
