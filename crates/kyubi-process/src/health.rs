//! Current process supervision over a bounded, read-only loopback channel.
//! Engines report their own progress; a listener or retained file never manufactures it.
use serde::{Deserialize, Serialize};
use std::{
    future::Future,
    io,
    net::SocketAddr,
    num::{NonZeroU64, NonZeroUsize},
    pin::Pin,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::AsyncWriteExt,
    net::{TcpListener, TcpStream},
    task::JoinSet,
};

/// Captured supervision policy. All operating values are provided by installation data.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Local endpoint shared by this runtime and its probe command.
    pub bind: SocketAddr,
    /// Largest complete request or reply frame, including LF.
    pub frame_bytes: NonZeroUsize,
    /// One whole connection, including the owned dependency observation.
    pub deadline_ms: NonZeroU64,
    /// Largest age of actual engine progress while running.
    pub progress_ms: NonZeroU64,
    /// Recovery grace, captured from the deployment's startup-probe budget.
    pub recovery_ms: NonZeroU64,
    /// Immediate concurrent observation admission, with no waiting connection queue.
    pub connections: NonZeroUsize,
    /// Caller-available bytes needed on the configured evidence volume for readiness.
    pub storage_reserve_bytes: NonZeroU64,
}
impl Settings {
    /// Capture opt-in installation data and its input budget; neither has a code default.
    pub fn configured() -> io::Result<Option<Self>> {
        match (
            std::env::var_os("KYUBI_PROBE_SETTINGS"),
            std::env::var_os("KYUBI_PROBE_SETTINGS_BYTES"),
        ) {
            (None, None) => Ok(None),
            (Some(path), Some(budget)) => {
                let budget: NonZeroUsize = budget
                    .into_string()
                    .map_err(|_| invalid("invalid runtime probe settings byte budget"))?
                    .parse()
                    .map_err(|_| invalid("invalid runtime probe settings byte budget"))?;
                Self::load(std::path::Path::new(&path), budget).map(Some)
            }
            _ => Err(invalid(
                "runtime probes need KYUBI_PROBE_SETTINGS and KYUBI_PROBE_SETTINGS_BYTES",
            )),
        }
    }
    /// Read bounded installation data; a working directory cannot change its meaning.
    pub fn load(path: &std::path::Path, bytes: NonZeroUsize) -> io::Result<Self> {
        if !path.is_absolute() {
            return Err(invalid("runtime probe settings need an absolute path"));
        }
        let data = kyubi_fs::read_bounded(path, bytes)?;
        let text = std::str::from_utf8(&data)
            .map_err(|_| invalid("runtime probe settings are not UTF-8"))?;
        let settings: Self =
            toml::from_str(text).map_err(|_| invalid("invalid runtime probe settings"))?;
        settings.validate()?;
        Ok(settings)
    }
    /// Refuse remote exposure, unrepresentable deadlines and admission capacities.
    pub fn validate(&self) -> io::Result<()> {
        if !self.bind.ip().is_loopback()
            || self.bind.port() == 0
            || Instant::now()
                .checked_add(Duration::from_millis(self.deadline_ms.get()))
                .is_none()
            || Instant::now()
                .checked_add(Duration::from_millis(self.progress_ms.get()))
                .is_none()
            || Instant::now()
                .checked_add(Duration::from_millis(self.recovery_ms.get()))
                .is_none()
        {
            return Err(invalid("invalid local runtime probe settings"));
        }
        crate::Admission::new(self.connections)
            .map_err(|_| invalid("invalid runtime probe capacity"))?;
        for phase in [
            Phase::Starting,
            Phase::Running,
            Phase::Blocked,
            Phase::Stopped,
        ] {
            let reply = Observation {
                phase,
                progress_age_ms: u64::MAX,
                dependencies_ready: false,
            };
            crate::encode_private(&reply, self.frame_bytes.get())
                .map_err(|_| invalid("runtime probe frame budget cannot hold its typed reply"))?;
        }
        Ok(())
    }
}

/// The three independent deployment questions; these are wire vocabulary, not site policy.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Recovery completed, or a known storage fault is deliberately parked for intervention.
    Startup,
    /// The owner is progressing or deliberately blocked; restarting storage is not a repair.
    Liveness,
    /// The owner is progressing and its required durable dependencies are available.
    Readiness,
}
impl std::str::FromStr for Kind {
    type Err = io::Error;
    fn from_str(text: &str) -> io::Result<Self> {
        serde_json::from_value(serde_json::Value::String(text.into()))
            .map_err(|_| invalid("unknown runtime probe kind"))
    }
}
/// Current owned runtime phase, never inferred from a retained snapshot.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Valid recovery or initial setup is still in progress.
    Starting,
    /// Normal owner progress has begun.
    Running,
    /// A known durable-storage failure needs intervention; traffic is refused.
    Blocked,
    /// The owner has stopped.
    Stopped,
}
/// Bounded typed observation. Contains no source names, credentials or raw diagnostics.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    /// Current owner phase.
    pub phase: Phase,
    /// Monotonic age of progress reported by that owner, not by a sampler.
    pub progress_age_ms: u64,
    /// The latest current observation of required dependencies.
    pub dependencies_ready: bool,
}
impl Observation {
    /// Decide one question using the client's captured policy.
    pub fn passes(&self, kind: Kind, settings: &Settings) -> bool {
        let fresh = self.progress_age_ms <= settings.progress_ms.get();
        match kind {
            Kind::Startup => self.phase == Phase::Blocked || self.phase == Phase::Running && fresh,
            Kind::Liveness => match self.phase {
                Phase::Starting => self.progress_age_ms <= settings.recovery_ms.get(),
                Phase::Blocked => true,
                Phase::Running => fresh,
                Phase::Stopped => false,
            },
            Kind::Readiness => self.phase == Phase::Running && fresh && self.dependencies_ready,
        }
    }
}
#[derive(Debug)]
struct Progress {
    phase: Phase,
    at: Instant,
    dependencies: bool,
}
/// Constant-size process-local observation shared with the actual engine owner.
#[derive(Debug, Clone)]
pub struct Watch(Arc<Mutex<Progress>>);
impl Default for Watch {
    fn default() -> Self {
        Self::new()
    }
}
impl Watch {
    /// Begin recovery. Only the actual owner should call the progress methods.
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(Progress {
            phase: Phase::Starting,
            at: Instant::now(),
            dependencies: false,
        })))
    }
    /// The actual owner completed a useful step; does not clear a dependency refusal.
    pub fn progress(&self) {
        if let Ok(mut state) = self.0.lock() {
            state.at = Instant::now();
        }
    }
    /// Recovery or a successful retry established normal operation.
    pub fn running(&self) {
        self.set(Phase::Running, true);
    }
    /// A new, actual recovery attempt begins; this is never a sampler heartbeat.
    pub fn recovering(&self) {
        self.set(Phase::Starting, false);
    }
    /// A known storage fault refuses readiness without a destructive restart loop.
    pub fn blocked(&self) {
        self.set(Phase::Blocked, false);
    }
    /// The owner no longer runs. A surviving read-side reference cannot claim otherwise.
    pub fn stopped(&self) {
        self.set(Phase::Stopped, false);
    }
    fn set(&self, phase: Phase, dependencies: bool) {
        if let Ok(mut state) = self.0.lock() {
            // One runtime's stopped state is terminal. A late dependency result or
            // completed storage job cannot revive it; another runtime gets a new watch.
            if state.phase == Phase::Stopped && phase != Phase::Stopped {
                return;
            }
            *state = Progress {
                phase,
                dependencies,
                at: Instant::now(),
            };
        }
    }
    /// Read the current process-local state without changing its age.
    pub fn observe(&self) -> Observation {
        self.at(Instant::now())
    }
    fn at(&self, now: Instant) -> Observation {
        match self.0.lock() {
            Ok(state) => Observation {
                phase: state.phase,
                dependencies_ready: state.dependencies,
                progress_age_ms: u64::try_from(now.saturating_duration_since(state.at).as_millis())
                    .unwrap_or(u64::MAX),
            },
            Err(_) => Observation {
                phase: Phase::Stopped,
                dependencies_ready: false,
                progress_age_ms: u64::MAX,
            },
        }
    }
}
/// Current owner/dependency observation. Implementations never mutate business/device state.
pub type Observe = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Observation> + Send>> + Send + Sync>;

/// A current, bounded round trip to an engine's actual owner/dependencies.
#[derive(Debug, Clone, Copy)]
pub enum Dependency {
    /// The owner completed its dependency observation successfully.
    Ready,
    /// A known durable dependency failed; no traffic, no restart-as-repair.
    Unavailable,
    /// Its bounded work queue is occupied; no observation was admitted.
    Busy,
    /// The actual owner has stopped unexpectedly.
    Closed,
}
/// Optional current owner check, installed once by the composition boundary.
pub type Check = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Dependency> + Send>> + Send + Sync>;

/// Owned process supervision used by independent runtimes, with no domain/protocol logic.
pub struct Supervisor {
    watch: Watch,
    check: Arc<std::sync::RwLock<Option<Check>>>,
    volume: Arc<std::sync::RwLock<Option<Arc<Volume>>>>,
    settings: Settings,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<io::Result<()>>>,
}
impl Supervisor {
    /// Bind before recovery starts, so recovery and a failed evidence volume are visible.
    pub async fn start(settings: Settings) -> io::Result<Self> {
        let watch = Watch::new();
        let read_watch = watch.clone();
        let check: Arc<std::sync::RwLock<Option<Check>>> = Arc::default();
        let read_check = check.clone();
        let volume: Arc<std::sync::RwLock<Option<Arc<Volume>>>> = Arc::default();
        let read_volume = volume.clone();
        let observe: Observe = Arc::new(move || {
            let watch = read_watch.clone();
            let checks = read_check.clone();
            let volumes = read_volume.clone();
            Box::pin(async move {
                let chosen = match checks.read() {
                    Ok(slot) => slot.clone(),
                    Err(_) => {
                        watch.stopped();
                        return watch.observe();
                    }
                };
                let mut busy = false;
                if let Some(check) = chosen {
                    match check().await {
                        Dependency::Ready => watch.running(),
                        Dependency::Unavailable => watch.blocked(),
                        Dependency::Busy => busy = true,
                        Dependency::Closed => watch.stopped(),
                    }
                }
                let selected_volume = match volumes.read() {
                    Ok(slot) => slot.clone(),
                    Err(_) => {
                        watch.stopped();
                        return watch.observe();
                    }
                };
                let mut observed = match selected_volume {
                    Some(volume) => volume.observe(&watch).await,
                    None => {
                        let mut observed = watch.observe();
                        if observed.phase == Phase::Running {
                            observed.phase = Phase::Starting;
                        }
                        observed.dependencies_ready = false;
                        observed
                    }
                };
                if busy {
                    observed.dependencies_ready = false;
                }
                observed
            })
        });
        let server = Server::bind(settings.clone(), observe).await?;
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(server.serve(async {
            let _ = stopped.await;
        }));
        Ok(Self {
            watch,
            check,
            volume,
            settings,
            stop: Some(stop),
            task: Some(task),
        })
    }
    /// Inject this into the actual owner's loop, not an independent sampling timer.
    pub fn watch(&self) -> Watch {
        self.watch.clone()
    }
    /// Capture the actual configured evidence directory, never the system/config volume.
    /// Before it is known, a running state cannot satisfy startup or readiness.
    pub fn storage(&self, directory: std::path::PathBuf) -> io::Result<()> {
        let mut slot = self
            .volume
            .write()
            .map_err(|_| invalid("runtime storage observation is unavailable"))?;
        if slot.is_some() {
            return Err(invalid("runtime storage observation is already registered"));
        }
        *slot = Some(Arc::new(Volume::new(directory, &self.settings)?));
        Ok(())
    }
    /// Register the actual owner query when recovery has produced that owner.
    pub fn using(&self, check: Check) -> io::Result<()> {
        let mut slot = self
            .check
            .write()
            .map_err(|_| invalid("runtime dependency observation is unavailable"))?;
        if slot.is_some() {
            return Err(invalid(
                "runtime dependency observation is already registered",
            ));
        }
        *slot = Some(check);
        Ok(())
    }
    /// Stop and join the listener; it cannot outlive its owning runtime.
    pub async fn close(mut self) -> io::Result<()> {
        self.watch.stopped();
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(task) = self.task.take() {
            task.await
                .map_err(|_| invalid("runtime supervision worker stopped"))??;
        }
        Ok(())
    }
}
impl Drop for Supervisor {
    fn drop(&mut self) {
        self.watch.stopped();
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

type MeasureVolume =
    Arc<dyn Fn(&std::path::Path) -> io::Result<kyubi_fs::VolumeBytes> + Send + Sync>;
/// Readiness on the actual evidence volume, using the shared filesystem probe.
/// Real blocking jobs retain admission after cancellation of their requesting future.
pub struct Volume {
    directory: std::path::PathBuf,
    reserve: NonZeroU64,
    admission: Arc<crate::Admission>,
    measure: MeasureVolume,
}
impl Volume {
    /// Capture a directory and the installation's bounded observation policy.
    pub fn new(directory: std::path::PathBuf, settings: &Settings) -> io::Result<Self> {
        Ok(Self {
            directory,
            reserve: settings.storage_reserve_bytes,
            admission: Arc::new(
                crate::Admission::new(settings.connections)
                    .map_err(|_| invalid("invalid runtime volume observation capacity"))?,
            ),
            measure: Arc::new(kyubi_fs::volume_bytes),
        })
    }
    /// Observe off the async executor. Busy observation refuses readiness without queueing.
    pub async fn observe(&self, watch: &Watch) -> Observation {
        let mut observed = watch.observe();
        if observed.phase != Phase::Running {
            return observed;
        }
        let Ok(permit) = self.admission.acquire() else {
            observed.dependencies_ready = false;
            return observed;
        };
        let path = self.directory.clone();
        let measure = self.measure.clone();
        let measured = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            measure(&path)
        })
        .await;
        // Include time spent in storage; an early snapshot must not conceal a stale owner.
        observed = watch.observe();
        if observed.phase != Phase::Running {
            return observed;
        }
        match measured {
            Ok(Ok(bytes)) if bytes.available >= self.reserve.get() => observed,
            Ok(_) => {
                observed.phase = Phase::Blocked;
                observed.dependencies_ready = false;
                observed
            }
            Err(_) => {
                observed.phase = Phase::Stopped;
                observed.dependencies_ready = false;
                observed
            }
        }
    }
}

/// Read-only listener with bounded frames, observation tasks and connection lifetimes.
pub struct Server {
    listener: TcpListener,
    settings: Settings,
    observe: Observe,
}
impl Server {
    /// Bind the explicitly configured local endpoint.
    pub async fn bind(settings: Settings, observe: Observe) -> io::Result<Self> {
        settings.validate()?;
        let listener = TcpListener::bind(settings.bind).await?;
        Ok(Self {
            listener,
            settings,
            observe,
        })
    }
    /// Serve until stopped, then abort/join only this listener's bounded observation tasks.
    pub async fn serve(self, stop: impl Future<Output = ()>) -> io::Result<()> {
        let admission = crate::Admission::new(self.settings.connections)
            .map_err(|_| invalid("invalid runtime probe capacity"))?;
        let mut tasks = JoinSet::new();
        tokio::pin!(stop);
        let result = loop {
            while tasks.try_join_next().is_some() {}
            tokio::select! {
                _ = &mut stop => break Ok(()),
                _ = tasks.join_next(), if !tasks.is_empty() => {},
                accepted = self.listener.accept() => {
                    let (stream, peer) = match accepted { Ok(pair) => pair, Err(error) => break Err(error) };
                    if !peer.ip().is_loopback() { continue; }
                    // Retained completed handles obey the same cap as running work.
                    if tasks.len() >= self.settings.connections.get() { continue; }
                    let Ok(permit) = admission.acquire() else { continue; };
                    let settings = self.settings.clone();
                    let observe = self.observe.clone();
                    let until = Instant::now() + Duration::from_millis(settings.deadline_ms.get());
                    tasks.spawn(async move {
                        let _permit = permit;
                        // A failed observation never produces a successful fallback answer.
                        let _ = within(until, answer(stream, &settings, &observe, until)).await;
                    });
                }
            }
        };
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
        result
    }
}
async fn answer(
    stream: TcpStream,
    settings: &Settings,
    observe: &Observe,
    until: Instant,
) -> io::Result<()> {
    let (input, mut output) = stream.into_split();
    let mut input = crate::framing::PrivateInput::new(input, settings.frame_bytes);
    let bytes = input
        .frame()
        .await
        .map_err(|_| invalid("runtime probe request unavailable"))?;
    let _: Kind =
        serde_json::from_slice(bytes).map_err(|_| invalid("invalid runtime probe request"))?;
    let reply = observe().await;
    before(until)?;
    let bytes = crate::encode_private(&reply, settings.frame_bytes.get())
        .map_err(|_| invalid("runtime probe reply exceeds its byte budget"))?;
    output.write_all(&bytes).await?;
    output.shutdown().await
}
/// Ask the current runtime under one total deadline; never read retained state as a fallback.
pub async fn ask(settings: &Settings, kind: Kind) -> io::Result<Observation> {
    settings.validate()?;
    let until = Instant::now() + Duration::from_millis(settings.deadline_ms.get());
    within(until, async {
        let mut stream = TcpStream::connect(settings.bind).await?;
        let bytes = crate::encode_private(&kind, settings.frame_bytes.get())
            .map_err(|_| invalid("runtime probe request exceeds its byte budget"))?;
        stream.write_all(&bytes).await?;
        let mut input = crate::framing::PrivateInput::new(stream, settings.frame_bytes);
        let bytes = input
            .frame()
            .await
            .map_err(|_| invalid("runtime probe reply unavailable"))?;
        serde_json::from_slice(bytes).map_err(|_| invalid("invalid runtime probe reply"))
    })
    .await
}
fn expired() -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        "runtime probe did not answer before its deadline",
    )
}
fn before(until: Instant) -> io::Result<()> {
    if Instant::now() >= until {
        Err(expired())
    } else {
        Ok(())
    }
}
async fn within<T>(until: Instant, work: impl Future<Output = io::Result<T>>) -> io::Result<T> {
    before(until)?;
    let result = tokio::time::timeout_at(tokio::time::Instant::from_std(until), work).await;
    // Tokio may poll ready work first after a scheduling stall. Expiry still wins.
    before(until)?;
    result.map_err(|_| expired())?
}
fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    fn settings() -> Settings {
        Settings {
            bind: "127.0.0.1:9483".parse().unwrap(),
            frame_bytes: 1024.try_into().unwrap(),
            deadline_ms: 1000.try_into().unwrap(),
            progress_ms: 5000.try_into().unwrap(),
            recovery_ms: 7200000.try_into().unwrap(),
            connections: 2.try_into().unwrap(),
            storage_reserve_bytes: 16384.try_into().unwrap(),
        }
    }
    #[tokio::test]
    async fn late_ready_work_and_already_expired_work_cannot_report_success() {
        let error = within(Instant::now() + Duration::from_millis(1), async {
            std::thread::sleep(Duration::from_millis(5));
            Ok(())
        })
        .await
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        let mut polled = false;
        let error = within(Instant::now(), async {
            polled = true;
            Ok(())
        })
        .await
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(!polled);
    }
    #[test]
    fn recovery_idle_blocked_stale_and_stopped_have_distinct_meanings() {
        let policy = settings();
        let watch = Watch::new();
        let starting = watch.at(Instant::now() + Duration::from_secs(3600));
        assert!(!starting.passes(Kind::Startup, &policy));
        assert!(starting.passes(Kind::Liveness, &policy));
        assert!(!starting.passes(Kind::Readiness, &policy));
        let hung_recovery =
            watch.at(Instant::now() + Duration::from_millis(policy.recovery_ms.get() + 1));
        assert!(!hung_recovery.passes(Kind::Liveness, &policy));
        watch.running();
        assert!(watch.observe().passes(Kind::Readiness, &policy));
        let stale = watch.at(Instant::now() + Duration::from_millis(policy.progress_ms.get() + 1));
        assert!(!stale.passes(Kind::Liveness, &policy));
        assert!(!stale.passes(Kind::Readiness, &policy));
        watch.progress();
        assert!(watch.observe().passes(Kind::Liveness, &policy));
        watch.blocked();
        let blocked = watch.at(Instant::now() + Duration::from_secs(3600));
        assert!(blocked.passes(Kind::Startup, &policy));
        assert!(blocked.passes(Kind::Liveness, &policy));
        assert!(!blocked.passes(Kind::Readiness, &policy));
        watch.progress();
        assert!(!watch.observe().passes(Kind::Readiness, &policy));
        watch.stopped();
        watch.running();
        watch.progress();
        for kind in [Kind::Startup, Kind::Liveness, Kind::Readiness] {
            assert!(!watch.observe().passes(kind, &policy));
        }
    }
    #[test]
    fn remote_bindings_and_zero_ports_refuse() {
        let mut policy = settings();
        for address in ["0.0.0.0:9483", "[::]:9483", "127.0.0.1:0"] {
            policy.bind = address.parse().unwrap();
            assert!(policy.validate().is_err());
        }
    }

    async fn serving(
        mut policy: Settings,
        observe: Observe,
    ) -> (
        Settings,
        tokio::sync::oneshot::Sender<()>,
        tokio::task::JoinHandle<io::Result<()>>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        policy.bind = listener.local_addr().unwrap();
        let server = Server {
            listener,
            settings: policy.clone(),
            observe,
        };
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(server.serve(async {
            let _ = stopped.await;
        }));
        (policy, stop, task)
    }
    #[tokio::test]
    async fn idle_owner_answers_but_a_stopped_listener_never_has_a_retained_fallback() {
        let watch = Watch::new();
        watch.running();
        let read: Observe = Arc::new(move || {
            let watch = watch.clone();
            Box::pin(async move {
                // A real owner query is progress even when its source sends no new values.
                watch.progress();
                watch.observe()
            })
        });
        let (policy, stop, task) = serving(settings(), read).await;
        assert!(
            ask(&policy, Kind::Readiness)
                .await
                .unwrap()
                .passes(Kind::Readiness, &policy)
        );
        stop.send(()).unwrap();
        task.await.unwrap().unwrap();
        assert!(ask(&policy, Kind::Liveness).await.is_err());
    }
    #[tokio::test]
    async fn hostile_or_oversized_frames_close_without_stopping_the_listener() {
        let watch = Watch::new();
        watch.running();
        let read: Observe = Arc::new(move || {
            let watch = watch.clone();
            Box::pin(async move { watch.observe() })
        });
        let (policy, stop, task) = serving(settings(), read).await;
        for bytes in [
            b"{not a request}\n".to_vec(),
            vec![b'x'; policy.frame_bytes.get()],
        ] {
            use tokio::io::AsyncReadExt as _;
            let mut stream = TcpStream::connect(policy.bind).await.unwrap();
            stream.write_all(&bytes).await.unwrap();
            let mut answer = Vec::new();
            // A reset and a clean EOF both refuse; no typed success bytes may be returned.
            let _ = tokio::time::timeout(
                Duration::from_millis(policy.deadline_ms.get()),
                stream.read_to_end(&mut answer),
            )
            .await
            .unwrap();
            assert!(answer.is_empty());
            assert!(
                ask(&policy, Kind::Readiness)
                    .await
                    .unwrap()
                    .passes(Kind::Readiness, &policy)
            );
        }
        stop.send(()).unwrap();
        task.await.unwrap().unwrap();
    }
    #[tokio::test]
    async fn one_blocked_observation_refuses_the_next_and_shutdown_cancels_owned_work() {
        let mut policy = settings();
        policy.connections = NonZeroUsize::MIN;
        let entered = Arc::new(tokio::sync::Notify::new());
        let signalled = entered.clone();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = calls.clone();
        let read: Observe = Arc::new(move || {
            let signalled = signalled.clone();
            let counted = counted.clone();
            Box::pin(async move {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                signalled.notify_one();
                std::future::pending::<Observation>().await
            })
        });
        let (policy, stop, task) = serving(policy, read).await;
        let first_policy = policy.clone();
        let first = tokio::spawn(async move { ask(&first_policy, Kind::Readiness).await });
        tokio::time::timeout(
            Duration::from_millis(policy.deadline_ms.get()),
            entered.notified(),
        )
        .await
        .unwrap();
        assert!(ask(&policy, Kind::Readiness).await.is_err());
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        stop.send(()).unwrap();
        task.await.unwrap().unwrap();
        assert!(first.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn cancelled_volume_work_keeps_its_slot_until_the_real_syscall_finishes() {
        let mut policy = settings();
        policy.connections = NonZeroUsize::MIN;
        let started = Arc::new(tokio::sync::Notify::new());
        let notified = started.clone();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = calls.clone();
        let (release, released) = std::sync::mpsc::channel();
        let released = Mutex::new(released);
        let mut volume =
            Volume::new(std::path::PathBuf::from("unused fixture path"), &policy).unwrap();
        volume.measure = Arc::new(move |_| {
            if counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                notified.notify_one();
                released.lock().unwrap().recv().unwrap();
            }
            Ok(kyubi_fs::VolumeBytes {
                total: u64::MAX,
                free: u64::MAX,
                available: u64::MAX,
            })
        });
        let volume = Arc::new(volume);
        let watch = Watch::new();
        watch.running();
        let running_volume = volume.clone();
        let running_watch = watch.clone();
        let first = tokio::spawn(async move { running_volume.observe(&running_watch).await });
        tokio::time::timeout(
            Duration::from_millis(policy.deadline_ms.get()),
            started.notified(),
        )
        .await
        .unwrap();
        first.abort();
        assert!(first.await.unwrap_err().is_cancelled());
        assert_eq!(volume.admission.available(), 0);
        let busy = volume.observe(&watch).await;
        assert!(!busy.passes(Kind::Readiness, &policy));
        assert!(busy.passes(Kind::Liveness, &policy));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        release.send(()).unwrap();
        tokio::time::timeout(Duration::from_millis(policy.deadline_ms.get()), async {
            while volume.admission.available() == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        watch.progress();
        assert!(
            volume
                .observe(&watch)
                .await
                .passes(Kind::Readiness, &policy)
        );
    }
    #[tokio::test]
    async fn missing_or_full_volume_is_not_ready_and_does_not_request_a_restart() {
        let policy = settings();
        let watch = Watch::new();
        watch.running();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("evidence");
        let mut volume = Volume::new(path.clone(), &policy).unwrap();
        let missing = volume.observe(&watch).await;
        assert!(!missing.passes(Kind::Readiness, &policy));
        assert!(missing.passes(Kind::Liveness, &policy));
        std::fs::create_dir(&path).unwrap();
        assert!(
            volume
                .observe(&watch)
                .await
                .passes(Kind::Readiness, &policy)
        );
        volume.measure = Arc::new(|_| {
            Ok(kyubi_fs::VolumeBytes {
                total: 1024,
                free: 0,
                available: 0,
            })
        });
        let full = volume.observe(&watch).await;
        assert!(!full.passes(Kind::Readiness, &policy));
        assert!(full.passes(Kind::Liveness, &policy));
        watch.stopped();
        assert!(!volume.observe(&watch).await.passes(Kind::Liveness, &policy));
    }
    #[test]
    fn installation_data_is_bounded_and_malformed_policy_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("probe.toml");
        let text = "bind='127.0.0.1:9483'\nframe_bytes=1024\ndeadline_ms=1000\nprogress_ms=5000\nrecovery_ms=7200000\nconnections=2\nstorage_reserve_bytes=16384\n";
        std::fs::write(&file, text).unwrap();
        let limit = NonZeroUsize::new(text.len()).unwrap();
        Settings::load(&file, limit).unwrap();
        assert!(Settings::load(&file, NonZeroUsize::MIN).is_err());
        for (from, to) in [
            ("connections=2", "connections=0"),
            ("frame_bytes=1024", "frame_bytes=1"),
            ("127.0.0.1:9483", "0.0.0.0:9483"),
            ("deadline_ms=1000", "deadline_ms=0"),
            ("storage_reserve_bytes=16384", "storage_reserve_bytes=0"),
        ] {
            std::fs::write(&file, text.replace(from, to)).unwrap();
            assert!(Settings::load(&file, limit).is_err());
        }
        std::fs::write(&file, format!("{text}unknown='not a shell command'\n")).unwrap();
        assert!(Settings::load(&file, NonZeroUsize::new(4096).unwrap()).is_err());
    }
}
