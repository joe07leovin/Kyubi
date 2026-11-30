//! The site-exclusion proof (audit N02) with Kyubi's broker as the witness (the default): two
//! boxes, each with its own folder and its own link to the broker, writing to one disposable
//! target that keeps the highest fencing number it has seen (as a write package does, on its
//! own disk). The witness down is the broker stopped; it comes back on the same address.
//!
//! 1. The primary's link to the witness is cut and a person hands over: the old primary's
//!    last write comes before the new primary's first, and every write carries its tenure.
//! 2. The witness goes down: within ttl - margin nothing writes, and nothing until it is back.
//! 3. The old primary restarts and replays an old request: refused; it does not write.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kyubi_broker::Broker;
use kyubi_broker::settings::{LeaseName, Limits, Settings, User};
use kyubi_lease::keeper::{BrokerSettings, Keeper, LeaseSettings};
use kyubi_lease::testing::Link;

const TTL_MS: u64 = 3_000;
const MARGIN_MS: u64 = 800;
const LONGEST_WRITE: Duration = Duration::from_millis(200);

/// The disposable target: takes a write only from the highest fencing number it has seen,
/// kept in its own file so a restart of the target forgets nothing.
struct Target {
    file: PathBuf,
    writes: Mutex<Vec<(Instant, &'static str, u64, bool)>>,
}

impl Target {
    fn new(dir: &Path) -> Self {
        Self {
            file: dir.join("target-fence"),
            writes: Mutex::default(),
        }
    }
    fn highest(&self) -> u64 {
        std::fs::read_to_string(&self.file)
            .map(|t| t.trim().parse().unwrap())
            .unwrap_or(0)
    }
    fn write(&self, by: &'static str, fence: u64) -> bool {
        let mut writes = self.writes.lock().unwrap();
        let taken = fence >= self.highest();
        if taken {
            // Replaced whole (the target before and after its restart share the file).
            let temporary = self.file.with_extension(
                format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""),
            );
            std::fs::write(&temporary, fence.to_string()).unwrap();
            std::fs::rename(&temporary, &self.file).unwrap();
        }
        writes.push((Instant::now(), by, fence, taken));
        taken
    }
    fn taken(&self, by: &str) -> Vec<(Instant, u64)> {
        self.writes
            .lock()
            .unwrap()
            .iter()
            .filter(|w| w.1 == by && w.3)
            .map(|w| (w.0, w.2))
            .collect()
    }
}

fn settings(me: &str, folder: &Path, link: &Link, first: bool) -> LeaseSettings {
    // Pin the installed copy. Parallel fixture builds can replace Cargo's output
    // between the first grant and a later reconnect.
    let built = Path::new(env!("CARGO_BIN_EXE_kyubi-broker-witness"));
    let package = folder.join(built.file_name().unwrap());
    std::fs::copy(built, &package).unwrap();
    let sha256 = package_digest(&package);
    LeaseSettings {
        me: me.into(),
        boxes: vec!["box-a.example".into(), "box-b.example".into()],
        here: vec![format!("{me}.example")],
        ttl_ms: TTL_MS,
        margin_ms: MARGIN_MS,
        drift_ms: 300,
        take_file: folder.join("take"),
        take_at_start: first,
        kubernetes: None,
        broker: Some(BrokerSettings {
            package,
            sha256,
            frame_bytes: 64 * 1024,
            host: "127.0.0.1".into(),
            port: link.url.rsplit(':').next().unwrap().parse().unwrap(),
            lease: "example-writer".into(),
            password: format!("example:{me}-password"),
            ca_file: None,
            call_ms: 1_000,
            max_packet_bytes: 8 * 1024,
            plaintext_fixture: true,
        }),
    }
}

/// The links run on loopback, which `refuse_place` would refuse as "this box": the proof
/// builds the witness from the settings and checks the placement with the boxes' names.
fn keeper(settings: &LeaseSettings) -> Arc<Keeper> {
    let witness = settings
        .witness(&|reference: &str| {
            reference
                .strip_prefix("example:")
                .map(str::to_owned)
                .ok_or_else(|| reference.to_owned())
        })
        .unwrap();
    struct Named(Arc<dyn kyubi_lease_contract::Witness>);
    impl kyubi_lease_contract::Witness for Named {
        fn place(&self) -> String {
            "witness.example:8883".into()
        }
        fn read(&self) -> kyubi_lease_contract::Pending<'_, Option<kyubi_lease_contract::Lease>> {
            self.0.read()
        }
        fn acquire<'a>(
            &'a self,
            holder: &'a str,
            ttl: Duration,
            floor: u64,
        ) -> kyubi_lease_contract::Pending<'a, kyubi_lease_contract::Answer> {
            self.0.acquire(holder, ttl, floor)
        }
        fn renew<'a>(
            &'a self,
            holder: &'a str,
            generation: u64,
            ttl: Duration,
        ) -> kyubi_lease_contract::Pending<'a, kyubi_lease_contract::Answer> {
            self.0.renew(holder, generation, ttl)
        }
    }
    Arc::new(
        settings
            .keeper(Arc::new(Named(witness)), LONGEST_WRITE)
            .unwrap(),
    )
}

/// A box: its keeper renewing, and a writer asking the target every 20 ms while it may.
struct Box {
    keeper: Arc<Keeper>,
    stop: tokio::sync::watch::Sender<bool>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Box {
    fn start(name: &'static str, keeper: Arc<Keeper>, target: Arc<Target>) -> Self {
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let mut renewing = stopped.clone();
        let k = keeper.clone();
        let renew = tokio::spawn(async move {
            k.run(async move {
                let _ = renewing.changed().await;
            })
            .await;
        });
        let k = keeper.clone();
        let mut writing = stopped;
        let write = tokio::spawn(async move {
            loop {
                if let Some(fence) = k.may_write() {
                    target.write(name, fence);
                }
                tokio::select! {
                    _ = writing.changed() => break,
                    () = tokio::time::sleep(Duration::from_millis(20)) => {}
                }
            }
        });
        Self {
            keeper,
            stop,
            tasks: vec![renew, write],
        }
    }
    async fn stop(self) {
        let _ = self.stop.send(true);
        for t in self.tasks {
            t.await.unwrap();
        }
    }
}

fn broker_settings(dir: &Path, listen: &str) -> Settings {
    let user = |name: &str| User {
        name: name.into(),
        password: format!("example:{name}-password"),
        publish: vec![],
        subscribe: vec![],
        leases: vec!["example-writer".into()],
    };
    Settings {
        listen: listen.into(),
        state_dir: dir.to_owned(),
        tls: None,
        plaintext_fixture: true,
        limits: Limits {
            max_packet_bytes: 8 * 1024,
            connections: 32,
            max_topic_bytes: 128,
            max_filters: 4,
            max_properties: 16,
            subscriptions: 8,
            outbox: 32,
            inflight: 8,
            packets_per_second: 100,
            connect_ms: 2_000,
            keep_alive_s: 30,
            longest_lease_ms: TTL_MS,
            client_id_bytes: 256,
            retained_topics: 64,
            retained_bytes: 65_536,
        },
        users: vec![user("box-a"), user("box-b")],
        leases: vec![LeaseName {
            name: "example-writer".into(),
        }],
    }
}

/// The witness package's SHA-256, as an installation pins it.
fn package_digest(package: &Path) -> String {
    use sha2::Digest as _;
    let bytes = std::fs::read(package).unwrap();
    sha2::Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn secret(reference: &str) -> Result<String, String> {
    reference
        .strip_prefix("example:")
        .map(str::to_owned)
        .ok_or_else(|| reference.to_owned())
}

async fn until(what: &str, deadline: Duration, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(
            start.elapsed() < deadline,
            "{what} did not happen in {deadline:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_writer_through_a_partition_a_witness_outage_and_a_restart() {
    let (disk_a, disk_b, disk_t, disk_w) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let broker = Broker::start(broker_settings(disk_w.path(), "127.0.0.1:0"), &secret)
        .await
        .unwrap();
    let listen = broker.address().to_string();
    let at = format!("http://{listen}");
    let (link_a, link_b) = (Link::to(&at).await, Link::to(&at).await);
    let target = Arc::new(Target::new(disk_t.path()));
    let settings_a = settings("box-a", disk_a.path(), &link_a, true);
    let settings_b = settings("box-b", disk_b.path(), &link_b, false);
    let a = Box::start("box-a", keeper(&settings_a), target.clone());
    let b = Box::start("box-b", keeper(&settings_b), target.clone());
    until("box-a writing", Duration::from_secs(5), || {
        !target.taken("box-a").is_empty()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert!(
        target.taken("box-b").is_empty(),
        "the standby wrote while the primary held the site"
    );

    // 1. The primary is cut from the witness; a person hands over to box-b.
    link_a.cut();
    let cut = Instant::now();
    std::fs::write(&settings_b.take_file, "by example-engineer\n").unwrap();
    until("box-b writing", Duration::from_secs(15), || {
        !target.taken("box-b").is_empty()
    })
    .await;
    let a_writes = target.taken("box-a");
    let b_writes = target.taken("box-b");
    let a_last = a_writes.last().unwrap().0;
    let b_first = b_writes.first().unwrap().0;
    assert!(
        a_last < b_first,
        "the old primary wrote after the new one began"
    );
    assert!(
        a_last < cut + Duration::from_millis(TTL_MS - MARGIN_MS),
        "box-a wrote {:?} after the cut, past ttl - margin",
        a_last - cut
    );
    assert!(a_writes.iter().all(|w| w.1 == 1), "{a_writes:?}");
    assert!(b_writes.iter().all(|w| w.1 == 2), "{b_writes:?}");
    // The old primary, cut off but alive, has stopped: none of its attempts after b's first.
    assert!(
        target
            .writes
            .lock()
            .unwrap()
            .iter()
            .all(|w| !(w.1 == "box-a" && w.0 > b_first)),
        "box-a tried to write after box-b began"
    );
    println!(
        "cut at 0 ms: box-a's last write at {} ms, box-b's first at {} ms",
        (a_last.saturating_duration_since(cut)).as_millis(),
        (b_first - cut).as_millis()
    );

    // 2. The witness goes down: within ttl - margin nothing writes, and nothing after.
    tokio::time::sleep(Duration::from_millis(500)).await;
    broker.stop().await;
    let down = Instant::now();
    tokio::time::sleep(Duration::from_millis(TTL_MS + 1_000)).await;
    let after: Vec<_> = target
        .writes
        .lock()
        .unwrap()
        .iter()
        .filter(|w| w.0 >= down + Duration::from_millis(TTL_MS - MARGIN_MS))
        .cloned()
        .collect();
    assert!(after.is_empty(), "written with the witness down: {after:?}");
    assert!(b.keeper.may_write().is_none());
    println!(
        "witness down at 0 ms: last write at {} ms",
        target
            .writes
            .lock()
            .unwrap()
            .last()
            .map_or(0, |w| w.0.saturating_duration_since(down).as_millis())
    );

    // 3. The witness is back (the broker restarted on the same address: it gives no lease until
    //    the longest could have run out); the old primary restarts (its link joined) and
    //    replays an old request with its old number: the target refuses it, even after a
    //    restart of its own.
    let broker = Broker::start(broker_settings(disk_w.path(), &listen), &secret)
        .await
        .unwrap();
    a.stop().await;
    link_a.join();
    let restarted = Arc::new(Target::new(disk_t.path()));
    assert!(
        !restarted.write("box-a", 1),
        "a replayed request with number 1 was taken"
    );
    let a = Box::start("box-a", keeper(&settings_a), restarted.clone());
    tokio::time::sleep(Duration::from_millis(TTL_MS)).await;
    assert!(
        a.keeper.may_write().is_none(),
        "the restarted old primary may write"
    );
    assert!(restarted.taken("box-a").is_empty());
    // box-b (still asked to hold) takes the site again once the restarted broker gives
    // leases: a new tenure, above every number before it.
    until("box-b holding again", Duration::from_secs(15), || {
        b.keeper.may_write().is_some()
    })
    .await;
    assert_eq!(b.keeper.may_write(), Some(3));
    // Once box-b has written with 3, the target refuses an older tenure's number (it learns a
    // number only from a write that carries it).
    until("box-b writing with 3", Duration::from_secs(5), || {
        restarted.highest() == 3
    })
    .await;
    assert!(
        !restarted.write("box-a", 2),
        "an older tenure's write was taken"
    );
    a.stop().await;
    b.stop().await;
    broker.stop().await;
}
