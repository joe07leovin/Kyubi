//! Read-only screen views and the mapping edit a person makes on them. Every text value is
//! engine data (a tag, a pack word, a cause the engine already shows); this boundary holds no
//! vocabulary of its own.
use crate::{Digest, Name, Page};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    num::{NonZeroU64, NonZeroUsize},
};

/// Screen numbers a page uses, from the engine's settings, never from page code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenSettings {
    /// How often a page asks again.
    pub refresh_ms: NonZeroU64,
    /// Items a page asks for at once; never above the door's page budget.
    pub page_items: NonZeroUsize,
    /// A source with no reading for this long is shown as stale.
    pub stale_after_ms: NonZeroU64,
    /// How long a page waits for one change's job before it says the change did not finish.
    pub change_wait_ms: NonZeroU64,
    /// Values a name-position card shows before "Show all".
    pub card_values: NonZeroUsize,
    /// Calls a page may have in flight at once: the door's own per-caller limit, never a page number.
    pub calls_at_once: NonZeroUsize,
}

/// What the engine knows about whether a source is reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceState {
    /// Connected and readings arrive.
    Up,
    /// Connected or unknown, but no reading within the stale time.
    Stale,
    /// Down; the engine tries again at `next_try_ms`.
    Retrying,
    /// Down and not retried.
    Stopped,
    /// The status sample is too old to say anything about this source.
    Unknown,
}

/// One configured source, as `kyubi status` reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceView {
    /// Reviewed package and credential-free physical address, when configured.
    pub profile: Option<ConnectionView>,
    /// Configured source identity.
    pub source: String,
    /// Engine-derived state.
    pub state: SourceState,
    /// The engine's fixed cause, when it has one.
    pub cause: Option<String>,
    /// Beginning of the current outage.
    pub down_since_ms: Option<i64>,
    /// Last reading received.
    pub last_received_ms: Option<i64>,
    /// Next retry.
    pub next_try_ms: Option<i64>,
    /// Readings received in this run.
    pub received: u64,
}

/// Sources and the time of the status sample they come from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourcesView {
    /// Site and configured delivery metadata, independent of observed health.
    pub overview: SiteOverview,
    /// Engine clock when the view was made.
    pub at_ms: i64,
    /// When the status sample was taken; None when there is none.
    pub sampled_ms: Option<i64>,
    /// Bounded list.
    pub sources: Vec<SourceView>,
    /// Sources not listed because of the page budget.
    pub not_shown: u64,
}

/// A declared gap: the point has no data since `last_seen_ms`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GapView {
    /// Engine cause word, as `kyubi read` prints it.
    pub cause: String,
    /// Last good data.
    pub last_seen_ms: i64,
}

/// The latest record of one point, as `kyubi read` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadingView {
    /// Exact source identity; never recovered by splitting display text.
    pub source: Option<String>,
    /// The point's exact address at its source: with `source`, the signal a trend asks for.
    pub address: Option<String>,
    /// The source's own name for the point.
    pub point: String,
    /// Its meaning from the confirmed mapping; None when not mapped.
    pub meaning: Option<String>,
    /// Shown value; None when the latest record is a gap.
    pub value: Option<String>,
    /// Unit from the mapping.
    pub unit: Option<String>,
    /// Quality word from the quality words table; None when the source gives none.
    pub quality: Option<String>,
    /// Record time.
    pub at_ms: Option<i64>,
    /// Set when the latest record is a declared gap.
    pub gap: Option<GapView>,
    /// The tag's name is not confirmed now: never confirmed, or confirmed and waiting for a
    /// new look. Its readings are kept and sealed all the same.
    pub unconfirmed: bool,
    /// The source's own name in parts, split where the source's names split (the separator
    /// learned from them, not assumed); one part when they do not split. A screen groups by the
    /// leading parts.
    #[serde(default)]
    pub parts: Vec<String>,
}

/// One signal a trend asks for: the exact source identity and the point's address there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalRef {
    /// Exact source identity, as `ReadingView::source`.
    pub source: String,
    /// The point's address, as `ReadingView::address`.
    pub address: String,
}

/// One bucket: `[start_ms, min, max, avg, last, count]`, kept as an array so a full answer fits
/// the door's reply budget.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrendBucket(pub i64, pub f64, pub f64, pub f64, pub f64, pub u32);

/// One signal's downsampled history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrendSeries {
    /// The signal.
    pub signal: SignalRef,
    /// Bucket width used, in milliseconds.
    pub width_ms: i64,
    /// Buckets that hold readings, oldest first; a missing bucket is a gap, never filled in.
    pub buckets: Vec<TrendBucket>,
}

/// Downsampled history, one series per signal asked, in the order asked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrendView {
    /// The series.
    pub series: Vec<TrendSeries>,
}

/// How each source and output is flowing, as of `at_ms`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowsView {
    /// When the figures were taken.
    pub at_ms: i64,
    /// Every source the sealed log names, by name (up to the read side's cap).
    pub sources: Vec<SourceFlowView>,
    /// Configured outputs, by name.
    pub outputs: Vec<OutputFlowView>,
    /// Records about sources beyond the read side's cap, not counted here.
    pub not_tracked: u64,
}

/// One source's flow from the sealed log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceFlowView {
    /// The configured source.
    pub source: String,
    /// Readings sealed in the last `window_s` whole seconds.
    pub window_readings: u64,
    /// Seconds `window_readings` covers.
    pub window_s: u32,
    /// Reopened after a fault in the last 24 hours.
    pub reconnects_24h: u64,
    /// Gaps opened in the last 24 hours.
    pub gaps_24h: u64,
    /// Time those gaps had missing at least.
    pub missing_ms_24h: u64,
    /// Open since then, if open now.
    pub connected_since_ms: Option<i64>,
    /// The newest reading's receive time.
    pub last_reading_ms: Option<i64>,
}

/// One output's flow and what it sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputFlowView {
    /// The configured output.
    pub output: String,
    /// Records per second it delivered lately, as the output measures it; none before its
    /// first batch.
    pub records_per_second: Option<u64>,
    /// The last sealed record it confirmed delivered (a position in the log).
    pub acknowledged: Option<u64>,
    /// What it sends.
    pub sends: OutputSends,
}

/// What an output sends: each message's shape, where to, from which records, in what order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputSends {
    /// The message shapes its package serves (one per message).
    pub shapes: Vec<String>,
    /// Where each message goes, by the package's own field (Topic, Table), if it declares one.
    pub targets: Vec<SendTarget>,
    /// Records the next batch may hold, as the output sizes it.
    pub batch_records: Option<u64>,
}

/// One destination field of an output, as its package labels it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendTarget {
    /// The package's label for the field.
    pub label: String,
    /// Its configured value.
    pub value: String,
}

/// A plain JSON number (a point's value, limit or step). Equal when its bits are equal.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Number(pub f64);
impl PartialEq for Number {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}
impl Eq for Number {}
impl From<f64> for Number {
    fn from(n: f64) -> Self {
        Self(n)
    }
}

/// Writes on this box: what may be written within which limits, what waits for approval, and
/// the last writes with how each ended. Read only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WritesView {
    /// Points that may be written, from the write gateway's settings.
    pub points: Vec<WritablePoint>,
    /// People who may approve a write.
    pub approvers: u64,
    /// Requests waiting for approval, oldest first.
    pub waiting: Vec<WaitingWrite>,
    /// Last writes, newest first.
    pub last: Vec<LastWrite>,
    /// Waiting requests beyond the read side's cap, not listed.
    pub not_kept: u64,
    /// The gateway's policy in force (its digest), which a request or approval names; none
    /// when the gateway has not started yet.
    #[serde(default)]
    pub policy: Option<String>,
    /// Whether the person looking may ask for a write.
    #[serde(default)]
    pub you_request: bool,
    /// Whether the person looking may approve or refuse one.
    #[serde(default)]
    pub you_approve: bool,
    /// How writes are signed here: the signed approval policy the gateway sealed, its kill
    /// switch and the change waiting for admins' signatures; none on a box without a gateway.
    #[serde(default)]
    pub approvals: Option<crate::ApprovalsView>,
    /// Points another writer moved while Kyubi owns them: held, every write to them refused
    /// until an approver releases them (hole 31). Both values, when and where the other value
    /// was read.
    #[serde(default)]
    pub holds: Vec<HeldPoint>,
}

/// Who writes a point, as the signed approval policy says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointOwnership {
    /// Only Kyubi writes it; another writer holds it.
    Kyubi,
    /// Another system writes it; Kyubi never does.
    OtherWriter,
    /// Kyubi writes it only while the controller's permissive signal says yes.
    Handshake,
}

/// A point another writer moved while Kyubi owns it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeldPoint {
    /// The point.
    pub point: String,
    /// The value Kyubi last wrote or was writing, in the point's own value.
    pub kyubi: Option<Number>,
    /// The value the other writer left.
    pub other: Number,
    /// The unit, when the point declares one.
    #[serde(default)]
    pub unit: Option<String>,
    /// When the other value was read, UTC ms.
    pub seen_at_ms: i64,
    /// Where it was read (the reading's place in the source log).
    pub source: String,
    /// When the hold was sealed, UTC ms.
    pub held_at_ms: i64,
    /// The hold's digest, hex: what a release signs.
    pub hold: String,
    /// Approvers who signed its release so far, under the policy in force.
    pub released_by: Vec<String>,
    /// Distinct approvers its release needs (the point's class).
    pub releases_needed: u64,
    /// Whether the person looking may sign its release.
    #[serde(default)]
    pub you_release: bool,
}

/// One point that may be written, with its limits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WritablePoint {
    /// The name requests use.
    pub alias: String,
    /// Its source.
    pub source: String,
    /// Its address there.
    pub address: String,
    /// Smallest value a write may set.
    pub minimum: Number,
    /// Largest value a write may set.
    pub maximum: Number,
    /// Largest change from the value read just before.
    pub max_step: Number,
    /// How long a request stays valid.
    pub ttl_ms: u64,
    /// A business point: it creates a record (a work order) from fields, not a value; its
    /// limits do not apply.
    #[serde(default)]
    pub business: bool,
    /// The unit its values are in, when the point declares one (part of what is signed).
    #[serde(default)]
    pub unit: Option<String>,
    /// Who writes it, as the signed policy says; none before a policy is sealed.
    #[serde(default)]
    pub owner: Option<PointOwnership>,
    /// The source's deadband: a change smaller than it is never reported (so never another
    /// writer, never a failed read-back); none when the point has none.
    #[serde(default)]
    pub deadband: Option<Number>,
    /// What commissioning its fence showed (the controller refused a deliberately stale write,
    /// or did not), as the gateway sealed it; none before it was commissioned.
    #[serde(default)]
    pub fence: Option<PointFence>,
    /// Whether the person looking may commission it (an approver of its class with a key).
    #[serde(default)]
    pub you_commission: bool,
}

/// What commissioning a point's fence showed (write-ownership.md, 11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointFence {
    /// The controller refused the deliberately stale write and said so; when not, the point's
    /// writes are sent as unfenced, assumed.
    pub proven: bool,
    /// What happened, in the gateway's words.
    pub words: String,
    /// Who commissioned it.
    pub by: String,
    /// When, UTC ms.
    pub at_ms: i64,
}

/// One field of a business request, as asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteField {
    /// The field's name in the point's profile.
    pub name: String,
    /// Its value, as text.
    pub value: String,
}

/// A request waiting for approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaitingWrite {
    /// Request id.
    pub id: String,
    /// Source it would write.
    pub source: String,
    /// Address there.
    pub address: String,
    /// Value asked for.
    pub value: Number,
    /// Who asked.
    pub by: String,
    /// When it arrived.
    pub at_ms: i64,
    /// When it stops being valid.
    pub expires_ms: i64,
    /// Why, in the asker's words.
    pub reason: String,
    /// A business request's fields (the record it would create); empty for a device write.
    #[serde(default)]
    pub fields: Vec<WriteField>,
    /// The people whose approvals are signed so far (a class may need more than one).
    #[serde(default)]
    pub signed_by: Vec<String>,
    /// The unit of the point it would write, when the point declares one.
    #[serde(default)]
    pub unit: Option<String>,
}

/// How a write ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WriteOutcome {
    /// Refused at review.
    Rejected,
    /// Sent and accepted by the device.
    Sent,
    /// The device refused it.
    Refused,
    /// Not sent.
    NotSent,
    /// Sent, result unknown.
    Uncertain,
    /// Read back and confirmed.
    Confirmed,
    /// A person must check the device.
    ManualCheck,
    /// A business system created the record; its id is read back next.
    Created,
    /// Written, and the paired process value followed within its tolerance (for a business
    /// record: its id was read back).
    Reached,
    /// Written, but the paired process value did not follow in time.
    NotReached,
    /// Approved; waits to be sent when the point is free.
    Approved,
    /// Never sent, and never will be (expired, replaced, the gateway restarted, or a check
    /// failed just before sending).
    Cancelled,
}

/// One write and how it ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LastWrite {
    /// Request id.
    pub id: String,
    /// Its source, when the request is remembered.
    pub source: Option<String>,
    /// Its address there.
    pub address: Option<String>,
    /// The value asked for.
    pub value: Option<Number>,
    /// How it ended.
    pub outcome: WriteOutcome,
    /// When.
    pub at_ms: i64,
    /// The sealed events and independently observed values still available for this request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<WriteReceipt>,
}

/// The write log's evidence for the lifecycle of a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteReceipt {
    /// Original request.
    pub requested: Option<WriteReceiptStep>,
    /// Expiry sealed with the original request.
    pub expires_ms: Option<i64>,
    /// Signed approval.
    pub approved: Option<WriteReceiptStep>,
    /// Durable attempted write.
    pub attempted: Option<WriteReceiptStep>,
    /// Independent value before dispatch.
    pub before: Option<WriteReceiptStep>,
    /// Independent value afterward.
    pub readback: Option<WriteReceiptStep>,
    /// Evidence reference of the freshest event.
    pub evidence: String,
}

/// One audit event or reading, shown only with facts from its sealed record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteReceiptStep {
    /// Time of the event or independent reading.
    pub at_ms: i64,
    /// Requester or approver, if recorded on this event.
    pub actor: Option<String>,
    /// Observed value, when available.
    pub value: Option<Number>,
    /// Site-local sealed record address.
    pub evidence: String,
}

/// The health guard: each watch's latest level and what was shed, from its sealed events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuardView {
    /// Whether the guard has sealed anything on this box (false: it has not run here yet).
    pub running: bool,
    /// Each watch's latest level, by watch name.
    pub watches: Vec<GuardWatch>,
    /// What it shed or gave back, newest first.
    pub actions: Vec<GuardAction>,
    /// Older actions not listed.
    pub not_shown: u64,
}

/// One watch's latest level.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuardWatch {
    /// `memory`, `cpu`, `disk`, or `lag:<engine>`.
    pub watch: String,
    /// `ok`, `attention`, `short`, or `not measured: …`.
    pub said: String,
    /// What was measured, when it was.
    pub measured: Option<Number>,
    /// Since when, ms.
    pub at_ms: i64,
}

/// One thing the guard did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuardAction {
    /// `paused maths`, `slowed rules to one step in 4`, `resumed maths`.
    pub said: String,
    /// When, ms.
    pub at_ms: i64,
}

/// The sealed log's own account, from the log account read side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeptView {
    /// Records read.
    pub records: u64,
    /// Records by kind, most first.
    pub kinds: Vec<KeptKind>,
    /// The newest record.
    pub head: Option<KeptHead>,
    /// The chain check.
    pub check: ChainCheck,
}

/// Records of one kind in the sealed log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeptKind {
    /// The kind, as the log names it.
    pub kind: String,
    /// Records of that kind.
    pub records: u64,
}

/// The newest sealed record: its id and hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeptHead {
    /// Record id.
    pub id: u64,
    /// Its hash, hex.
    pub hash: String,
}

/// Where the chain check stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum ChainCheck {
    /// Nothing sealed yet.
    Empty,
    /// Every link from record `from` to the head holds.
    Holds {
        /// The first record checked.
        from: u64,
    },
    /// Record `at` does not continue the chain.
    Broken {
        /// The record.
        at: u64,
        /// Why.
        reason: String,
    },
}

/// Latest readings page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadingsView {
    /// Points known in all.
    pub total: u64,
    /// Points the engine stopped tracking at its configured limit.
    pub not_tracked: u64,
    /// Bounded page, ordered by point.
    pub page: Page<ReadingView>,
    /// While the latest readings are still being read back from the log after a start: how
    /// far. The page is empty then, so readings from before the stop are never shown as now.
    pub replaying: Option<ReplayView>,
}

/// How far a read side has read the log back after a start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplayView {
    /// Records read so far.
    pub read: u64,
    /// Records it reads before it is current (to the head when it last looked).
    pub of: u64,
}

/// One node of the plant tree; a leaf is a signal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantNode {
    /// Number of confirmed bound measures in this subtree.
    pub measures: u64,
    /// Engine-owned node identity, used to open its children.
    pub id: Name,
    /// The level's id from the schema pack; None for a signal.
    pub level: Option<String>,
    /// Shown text.
    pub label: String,
    /// Machine type, when the mapping gives one.
    pub class: Option<String>,
    /// Number of children.
    pub children: u64,
}

/// What a machine's kind should have, from the packs, checked on its own signals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KindRuleEffect {
    /// "must have".
    Must,
    /// "usually has".
    Usual,
    /// "can have".
    Can,
    /// "must not have".
    MustNot,
}

/// One signal of the machine that answers a rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSignal {
    /// The tag, by its source identity.
    pub tag: TagRef,
    /// Its name at the source.
    pub name: String,
    /// Its unit, when the mapping knows it.
    pub unit: Option<String>,
}

/// One rule of the machine's kind and the signals that answer it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindRuleView {
    /// How strong the rule is.
    pub effect: KindRuleEffect,
    /// The measures that would answer it (any one), as the pack words them.
    pub measures: Vec<String>,
    /// The pack's own sentence.
    pub sentence: String,
    /// The kind that declares it (the machine's own, or one it is a kind of).
    pub kind: String,
    /// This machine's signals that answer it; empty when none does.
    pub found: Vec<RuleSignal>,
}

/// One entity of the model as a SQL output lays it out: its columns and what they refer to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelTableView {
    /// The entity (assets, parts, points), as the schema pack names it.
    pub entity: String,
    /// Its columns, in the pack's order.
    pub columns: Vec<String>,
    /// Columns that refer to another entity: (column, entity).
    pub references: Vec<(String, String)>,
}

/// A relation the packs declare between two machines, with its words both ways.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkKindView {
    /// The pack's id, which a proposal names.
    pub id: String,
    /// From the first machine: "feeds".
    pub forward: String,
    /// From the second: "fed by".
    pub back: String,
}

/// Another machine at the end of a confirmed relation, with the words read from this one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkedNode {
    /// The pack's relation id.
    pub relation: String,
    /// Its words read from this machine ("feeds" or "fed by").
    pub word: String,
    /// The other machine.
    pub node: PlantNode,
}

/// A relation a person proposed, waiting for a person to approve or turn it down.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkProposalView {
    /// Its id, which a decision names.
    pub id: Name,
    /// The first machine.
    pub from: PlantNode,
    /// The pack's relation id.
    pub relation: String,
    /// Its words: "feeds".
    pub word: String,
    /// The second machine.
    pub to: PlantNode,
    /// Why, as the person wrote it.
    pub why: String,
    /// Who proposed it.
    pub by: String,
    /// When, ms since the epoch.
    pub at_ms: i64,
    /// A removal of a confirmed relation, not an addition.
    #[serde(default)]
    pub remove: bool,
}

/// The relations waiting for a person, and the digest a proposal or decision is made on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkProposalsView {
    /// The proposals, oldest first, at most the screen's page.
    pub items: Vec<LinkProposalView>,
    /// How many wait in all.
    pub total: u64,
    /// What a change is made on: a proposal or decision on an older list is refused.
    pub digest: Digest,
}

/// Pending site vocabulary evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindProposalsView {
    /// Unmatched tag and its observed axis (empty for untyped evidence).
    pub items: Vec<(String, String)>,
    /// Total pending before the display limit.
    pub total: u64,
}

/// A sentence read as a relation between two machines ("Pump 1 feeds Tank 2"): a draft a
/// person checks and proposes, never applied by itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkDraftView {
    /// The first machine.
    pub from: PlantNode,
    /// The pack's relation id.
    pub relation: String,
    /// Its words: "feeds".
    pub word: String,
    /// The second machine.
    pub to: PlantNode,
}

/// One machine's neighbourhood in the confirmed model, its kind's rules checked live, and how
/// a SQL output lays the model out. Vocabulary comes from the packs only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationshipsView {
    /// The machine.
    pub machine: PlantNode,
    /// The schema pack it is read with.
    pub schema: String,
    /// "is a": its kind, then what that is a kind of, nearest first.
    pub is_a: Vec<String>,
    /// "part of": what holds it, nearest first.
    pub part_of: Vec<PlantNode>,
    /// "has part": what it holds, at most the screen's page.
    pub has_part: Vec<PlantNode>,
    /// Parts past that page.
    pub has_part_not_shown: u64,
    /// Relations people confirmed from this machine to another ("feeds"), the pack's words.
    pub links_out: Vec<LinkedNode>,
    /// Relations people confirmed from another machine to this one ("fed by").
    pub links_in: Vec<LinkedNode>,
    /// The relations a person may propose, as the packs declare them.
    pub link_kinds: Vec<LinkKindView>,
    /// Proposals waiting for a person that name this machine.
    pub proposed: Vec<LinkProposalView>,
    /// Its kind's rules, each with the signals that answer it.
    pub rules: Vec<KindRuleView>,
    /// The model's entities as a SQL output lays them out.
    pub tables: Vec<ModelTableView>,
    /// Source-declared broader classes for this machine's selected kind.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub broader: Vec<String>,
    /// Equipment kinds evidenced across the site, in evidence order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidenced_kinds: Vec<String>,
    /// The machine kinds in the model: a SQL output on the model layout keeps a view per kind.
    #[serde(default)]
    pub kinds: Vec<String>,
    /// The configured outputs that write the model to SQL, with the names they use.
    #[serde(default)]
    pub outputs: Vec<ModelOutputView>,
}

/// A configured output that writes the model to SQL, as its settings and layout name it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelOutputView {
    /// The output's connection name.
    pub id: String,
    /// Its base table, as set.
    pub table: Option<String>,
    /// Its layout, as set (`context`: the shipped model layout).
    pub layout: String,
    /// The point register the readings refer to, when the layout names it.
    pub register: Option<String>,
    /// One view per kind in the model, when the layout names them: (kind, view).
    #[serde(default)]
    pub kind_views: Vec<(String, String)>,
}

/// Tags the plant tree does not hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unmapped {
    /// Answered No.
    pub declined: u64,
    /// Not sure yet.
    pub not_sure: u64,
    /// Configured but in no mapping row.
    pub not_in_mapping: u64,
}

/// Children of one node (or the top level).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantView {
    /// Mapping view digest this tree comes from.
    pub view: Digest,
    /// Unmapped summary.
    pub unmapped: Unmapped,
    /// Bounded children.
    pub page: Page<PlantNode>,
}

/// A tag in the mapping, by the source's identity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TagRef {
    /// Source.
    pub device: String,
    /// The source's address.
    pub address: String,
}

/// One cell of a mapping row, by its schema column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellView {
    /// Schema column name.
    pub column: String,
    /// Value.
    pub value: String,
}

/// An editable column, named by the schema pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColumnView {
    /// Schema column name.
    pub column: String,
    /// Header shown to people, from the pack.
    pub header: String,
}

/// A tag Kyubi is not sure of, with what the pre-fill guessed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnsureTag {
    /// Representative of the engine-owned look-alike group on this mapping view.
    /// Opaque to clients; confirmation still uses review/apply, never this identity alone.
    pub cohort: TagRef,
    /// Identity.
    pub tag: TagRef,
    /// The source's own name.
    pub name: String,
    /// Guessed cells.
    pub guess: Vec<CellView>,
    /// Confidence word from the mapping row.
    pub confidence: String,
    /// The pre-fill's plain reason.
    pub reason: String,
    /// Other unsure tags of the same shape (confirmable together).
    pub look_alikes: u64,
    /// What the mapping check says a Yes would still need; empty when it can be confirmed as is.
    pub problems: Vec<String>,
    /// Where the tag's name stands: `unknown`, `proposed`, `confirmed`, `to_reconfirm` or
    /// `rejected`.
    pub state: String,
    /// The machine the tag belongs to, known or proposed; empty when neither.
    pub machine: String,
    /// The name proposed from how the tag behaves; empty when none.
    pub proposed: String,
    /// Why behaviour proposes nothing, as a stable code (`no_clue`, `stopped`, `conflict`,
    /// `weak`, `out_of_range`); empty when it proposes. The words are in `reason`.
    pub unknown: String,
    /// What a person could do so behaviour can answer, such as starting the machine; empty
    /// when nothing. The engine never does it.
    pub ask: String,
    /// Questions for a person, such as a suspected unit; a question changes nothing.
    pub questions: Vec<String>,
    /// When the tag's level last shifted, if the engine saw it.
    pub shifted_at_ms: Option<i64>,
    /// The part of the name the naming pattern does not place yet (e.g. `GAA5`); empty when
    /// every part is placed.
    #[serde(default)]
    pub unmatched: String,
    /// The levels the pattern still lacks for this tag, as the schema labels them, in pack
    /// order (what `unmatched` could be); empty when none is missing.
    #[serde(default)]
    pub missing: Vec<String>,
}

/// One way a name can be confirmed, from the pattern pack; listed strongest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceView {
    /// Identity sent back with a confirmation.
    pub id: String,
    /// What a person reads.
    pub label: String,
    /// The engine must have seen the tag shift after the person was asked.
    pub needs_shift: bool,
}

/// How a group of names was formed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupBy {
    /// Every proposal at or above the site's Sure mark.
    Sure,
    /// Tags whose names share a pattern and whose proposals agree ("VSD*_SPEED").
    Pattern,
    /// The other proposals of one machine.
    Machine,
}

/// One tag in a group's preview: its name and what Kyubi proposes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamePreview {
    /// The tag.
    pub tag: TagRef,
    /// Its name in the source.
    pub name: String,
    /// What Kyubi proposes, as the name it would get.
    pub proposed: String,
}

/// Tags confirmed in one step. `key`, `count` and `digest` are given back with the
/// confirmation: a group that changed since it was shown is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameGroup {
    /// Stable identity of the group on this view.
    pub key: String,
    /// How it was formed.
    pub by: GroupBy,
    /// The pattern ("VSD*_SPEED") or the machine; empty for Sure.
    pub label: String,
    /// The proposal every member shares, in pattern form ("drive speed"); empty when they differ.
    pub proposed: String,
    /// Tags in it.
    pub count: u64,
    /// The first few, as a preview.
    pub preview: Vec<NamePreview>,
    /// Digest of exactly the tags it holds.
    pub digest: Digest,
}

/// A tag with no proposal, to be named one at a time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnknownName {
    /// Missing placement fields, using the configured display labels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// The tag.
    pub tag: TagRef,
    /// Its name in the source.
    pub name: String,
    /// Its machine, when known.
    pub machine: String,
    /// Tags of that machine still to name (biggest machine first).
    pub machine_tags: u64,
    /// Why there is no proposal.
    pub reason: String,
}

/// Every tag still to name, grouped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameGroupsView {
    /// The mapping this was read from; a confirmation is reviewed on it.
    pub view: Digest,
    /// The site's Sure mark, in percent of the evidence.
    pub sure_at_percent: u8,
    /// The Sure group; `count` 0 when there is none.
    pub sure: NameGroup,
    /// Likely groups, largest first.
    pub likely: Vec<NameGroup>,
    /// Likely groups not returned (over the limit).
    pub likely_not_shown: u64,
    /// Tags with no proposal, biggest machine first.
    pub unknown: Vec<UnknownName>,
    /// Unknown tags in all.
    pub unknown_total: u64,
}

/// Unsure tags page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnsureView {
    /// Mapping view digest; a change names it so a stale view is refused.
    pub view: Digest,
    /// Columns a correction may set.
    pub columns: Vec<ColumnView>,
    /// Evidence kinds a confirmation may carry, strongest first; empty when the packs list
    /// none.
    pub evidence: Vec<EvidenceView>,
    /// Unsure tags in all.
    pub total: u64,
    /// Bounded page.
    pub page: Page<UnsureTag>,
}

/// A word in the mapping that the dictionary does not know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnknownWord {
    /// Column header the word is in, from the pack.
    pub column: String,
    /// The word.
    pub word: String,
}

/// One mapping edit, exactly what a person does in the workbook.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "edit", rename_all = "snake_case", deny_unknown_fields)]
pub enum MappingEdit {
    /// Answer Yes to the guess as it stands.
    Confirm {
        /// The tag.
        tag: TagRef,
        /// Evidence kind, from the view's list; empty when the view lists none.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        evidence: String,
        /// When the person was asked to make it move, for kinds that need a shift seen.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        asked_at_ms: Option<i64>,
    },
    /// Set cells, then answer Yes.
    Correct {
        /// The tag.
        tag: TagRef,
        /// Schema column to value.
        cells: BTreeMap<String, String>,
        /// Evidence kind, from the view's list; empty when the view lists none.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        evidence: String,
    },
    /// Set one machine's kind: every tag of the machine gets it, confirmed, and it reaches every
    /// output (a SQL output's view per kind).
    SetKind {
        /// The machine (a model node).
        machine: Name,
        /// The kind, one the packs define.
        kind: String,
        /// Evidence kind, from the view's list; empty when the view lists none.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        evidence: String,
    },
    /// Answer Yes for every tag of one machine whose proposal is sure.
    ConfirmSure {
        /// The machine, as the view names it.
        machine: String,
        /// Evidence kind, from the view's list; empty when the view lists none.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        evidence: String,
    },
    /// Confirm every tag of one group exactly as the view showed it; with `fix_past_from`, every
    /// output also gets a correction from that time.
    ConfirmGroup {
        /// The group's key, count and digest from the view.
        key: String,
        /// Tags it held.
        count: u64,
        /// Digest of exactly those tags.
        digest: Digest,
        /// Evidence kind, from the view's list; empty when the view lists none.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        evidence: String,
        /// Fix the past too: outputs get a correction from this time (Unix ms).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fix_past_from: Option<i64>,
    },
    /// Turn a proposal down; the reason is kept with the tag.
    Reject {
        /// The tag.
        tag: TagRef,
        /// Why.
        reason: String,
    },
    /// Work was done on a machine: its confirmed names need a new look.
    Maintenance {
        /// The machine, as the view names it.
        machine: String,
    },
    /// Place tags by the naming pattern, as one audited group: with no tags, every waiting tag
    /// that fits (exactly `count` of them with `digest`, as the view showed); with tags, those
    /// (each by the pattern when it fits, else as Kyubi guessed); `cells` set the same place for
    /// every tag instead ("Change place").
    Place {
        /// The pattern as the person confirmed it.
        pattern: NamePattern,
        /// The tags; empty for every waiting tag that fits.
        #[serde(default)]
        tags: Vec<TagRef>,
        /// How many tags, as the view showed.
        count: u64,
        /// Digest of exactly those tags, as the view showed.
        digest: Digest,
        /// One place for every tag, by schema column; empty: the pattern's or the guess.
        #[serde(default)]
        cells: BTreeMap<String, String>,
        /// Evidence kind, from the view's list; empty when the view lists none.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        evidence: String,
        /// Earliest historical reading to correct when the operator explicitly requests it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fix_past_from: Option<i64>,
    },
    /// Undo a placing: the tags wait again (their names are kept, marked for a new look).
    Unplace {
        /// The tags the placing placed.
        tags: Vec<TagRef>,
    },
    /// Answer Yes for this tag and every unsure tag of the same shape.
    ConfirmLookAlikes {
        /// The example tag.
        tag: TagRef,
        /// Evidence kind, from the view's list; empty when the view lists none.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        evidence: String,
    },
}

/// Operator-provided site identity; independent of any particular hierarchy vocabulary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteView {
    /// Stable configured site ID.
    pub id: String,
    /// Operator-facing site name.
    pub label: String,
    /// Optional area or purpose description.
    #[serde(default)]
    pub purpose: String,
}
/// Reviewed package metadata. No settings map, credentials or secret references cross here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionView {
    /// Installed package ID.
    pub adapter: String,
    /// Exact installed version.
    pub version: String,
    /// Package-owned protocol or representation label.
    pub protocol: String,
    /// Canonical credential-free physical address, if declared.
    pub address: Option<String>,
    /// Configured selected channels.
    pub tags: u64,
    /// Reviewed collection intent, not observed health.
    pub enabled: bool,
    /// The package's own picture and tags, when it brings them and they pass the checks.
    #[serde(default)]
    pub presentation: Option<Presentation>,
}

/// What a package brings to be recognised by: a single-colour line icon (SVG path data on a
/// 16 x 16 grid, drawn as plain paths, never markup) and short tags (Plant, Poll, MQTT).
/// Checked by the engine before it crosses here: path letters and numbers only, bounded sizes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Presentation {
    /// Path data strings, each one `d` attribute.
    #[serde(default)]
    pub icon: Vec<String>,
    /// Short words that group packages.
    #[serde(default)]
    pub tags: Vec<String>,
}
/// Configured output with independently observed delivery state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DestinationView {
    /// Stable connection identity.
    pub id: String,
    /// Reviewed package metadata.
    pub profile: ConnectionView,
    /// Last observed state; absent until measured.
    pub state: Option<String>,
    /// Credential-redacted host diagnostic.
    pub cause: Option<String>,
    /// Last observed acknowledgement time.
    pub at_ms: Option<i64>,
    /// Pending records, if measured.
    pub backlog: Option<u64>,
}
/// Bounded site overview, with unknown measurements preserved as unknown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteOverview {
    /// Existing command help; no execution capability.
    pub command_help: BTreeMap<String, String>,
    /// Explicit site metadata from screen settings; none means not configured.
    pub site: Option<SiteView>,
    /// Collector identity.
    pub collector: String,
    /// Observed source workers with an epoch and an up session link.
    pub runtimes: u64,
    /// Confirmed mapped tags.
    pub named: u64,
    /// Naming proposals requiring review (separate from missing readings).
    pub needs_naming: u64,
    /// Distinct source-qualified named assets.
    pub assets: u64,
    /// Points missing a value or a name, without double-counting their overlap.
    pub missing: u64,
    /// Measured WAL segment bytes.
    pub log_bytes: Option<u64>,
    /// Filesystem capacity at the WAL location, not a fabricated WAL quota.
    pub capacity_bytes: Option<u64>,
    /// Storage observation time, independent of the status sample.
    pub storage_at_ms: Option<i64>,
    /// When intake paused because free space fell below the reserve; none while it runs.
    pub intake_paused_since_ms: Option<i64>,
    /// The free bytes the reserve keeps (or, while paused, waits for).
    pub reserve_bytes: Option<u64>,
    /// Values set aside unstored in the current pause (counted into DiskLow gaps).
    pub set_aside_values: Option<u64>,
    /// Configured outputs (including disabled ones), bounded by the door page budget.
    pub outputs: Vec<DestinationView>,
    /// Configured outputs outside this bounded response.
    pub outputs_not_shown: u64,
}
/// One confirmed mapping binding and its latest sealed reading, joined by identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasureView {
    /// Exact bound source tag.
    pub tag: TagRef,
    /// Mapping-provided measure name (raw address if unnamed).
    pub measure: String,
    /// Dictionary-provided signal category; no built-in category vocabulary.
    pub kind: Option<String>,
    /// Confirmed mapping unit.
    pub unit: Option<String>,
    /// Latest sealed reading or declared gap, absent until observed.
    pub reading: Option<ReadingView>,
}
/// Selected subtree's confirmed measures, with the ancestor relation supplied by the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasuresView {
    /// Owning machine metadata, absent for legacy non-owner tree selections.
    #[serde(default)]
    pub machine: Option<Box<MachineView>>,
    /// Same mapping revision as the plant tree.
    pub view: Digest,
    /// Selected node.
    pub node: PlantNode,
    /// Immediate containing node, when present.
    pub parent: Option<PlantNode>,
    /// Total bound measures in this subtree.
    pub total: u64,
    /// Bounded page.
    pub page: Page<MeasureView>,
}

/// How a machine is known. A code, never a word shown: the screens label it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Presence {
    /// A source declared it and tags are mapped to it.
    Measured,
    /// A source declared it and no tag is mapped to it: known, not measured.
    DeclaredOnly,
    /// Tags are mapped to it and no source declared it.
    Undeclared,
}

/// A schema-declared owning machine, with dictionary evidence, never a guessed tree level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineView {
    /// Stable model owner identity and measure count.
    pub node: PlantNode,
    /// Containing model node's label, empty when the owner has no parent.
    pub place: String,
    /// Selected schema identity.
    pub schema: String,
    /// Confirmed machine type when present.
    pub kind: Option<String>,
    /// Original required statements from the selected dictionary.
    pub requirements: Vec<String>,
    /// Where its signals come from: the sources its signals are read from, by name.
    #[serde(default)]
    pub sources: Vec<String>,
    /// Its newest reading among its signals, if any is tracked.
    #[serde(default)]
    pub last: Option<ReadingView>,
    /// How it is known: declared by a source, measured by tags, or both.
    pub presence: Presence,
}
/// Bounded owner inventory, grouped by its supplied place labels in the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachinesView {
    /// Current mapping revision.
    pub view: Digest,
    /// Total mapped owners.
    pub total: u64,
    /// Distinct declared places.
    pub places: u64,
    /// Bounded inventory page.
    pub page: Page<MachineView>,
}

/// Who is asking, as the door identified them from their login, and the roles the door knows.
/// A person's role comes with their login; another role needs another login.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewerView {
    /// The person; None for configured local anonymous access.
    pub person: Option<String>,
    /// Their role from the door's settings.
    pub role: Option<String>,
    /// Every role the door's settings name, in name order.
    pub roles: Vec<String>,
}

/// What a person has chosen so far for the site being set up, held by the engine. Nothing in it
/// runs until the reviewed draft is signed. It never holds a secret value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupDraft {
    /// The site's name as people say it; None until someone types it.
    #[serde(default)]
    pub site_name: Option<String>,
    /// The schema pack chosen to hold the site's context; None until chosen.
    #[serde(default)]
    pub schema: Option<String>,
    /// The site's one value for each level of its schema that is not a column of every tag
    /// (ISA-95's enterprise, say), by the level's field: new tags start with these.
    #[serde(default)]
    pub site_levels: BTreeMap<String, String>,
    /// The site template it was started from, if any.
    #[serde(default)]
    pub template: Option<String>,
    /// Starters of the template's stack chosen to set up with the site (deploy starters).
    #[serde(default)]
    pub stack: Vec<String>,
    /// Sources to read, in the order they were added.
    #[serde(default)]
    pub sources: Vec<DraftConnection>,
    /// Outputs to send to, in the order they were added.
    #[serde(default)]
    pub outputs: Vec<DraftConnection>,
    /// Who last chose each part (name, schema, sources, outputs) and when.
    #[serde(default)]
    pub parts: BTreeMap<String, DraftChange>,
    /// The last signing: who, when, and whether it was applied (with the reason if not).
    #[serde(default)]
    pub signed: Option<DraftSign>,
    /// Who changed the draft last, and when by the engine's clock; None for an untouched draft.
    #[serde(default)]
    pub changed: Option<DraftChange>,
}

/// Which way a connection carries data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// A source Kyubi reads.
    In,
    /// An output Kyubi sends to.
    Out,
}

/// One source or output in the draft, on an installed package. Secret fields hold only the
/// store's reference in `values`; the value itself never enters the draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftConnection {
    /// Connection name, as the device is called in the log.
    pub id: String,
    /// Installed package identifier.
    pub adapter: String,
    /// Installed package version.
    pub version: String,
    /// Settings by the package's field identifiers.
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    /// Secret fields kept in the secret store: who changed each and when.
    #[serde(default)]
    pub secrets: BTreeMap<String, DraftChange>,
    /// Points chosen to read, by address; empty reads what the package declares.
    #[serde(default)]
    pub points: Vec<String>,
    /// Points the last browse found, bounded by the engine.
    #[serde(default)]
    pub found: Vec<FoundPoint>,
    /// The last test, if any.
    #[serde(default)]
    pub test: Option<DraftTest>,
    /// A configured connection being changed: signing replaces it instead of adding one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replaces: bool,
    /// Certificate files uploaded for fields that take one: what each certifies and until when.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub certificates: BTreeMap<String, DraftCertificate>,
}

/// A certificate (or key) a person uploaded for a field; the file is kept by the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftCertificate {
    /// Whom the first certificate names (its subject); empty for a key.
    pub subject: String,
    /// Until when the first certificate is valid (ms); None for a key.
    pub not_after_ms: Option<i64>,
    /// Who uploaded it.
    pub by: String,
    /// When.
    pub at_ms: i64,
    /// The file's name as the person picked it, when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// A certificate file's name as a person picked it: plain (no folder, no control character),
/// at most 255 bytes.
pub fn plain_file_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= 255
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
        && name != "."
        && name != ".."
}

/// A point a browse found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FoundPoint {
    /// The channel exactly as the package reads it (its address, protocol and encoding).
    pub channel: kyubi_adapter_contract::adapter_source::WireChannel,
    /// The source's own name for it, if it gives one.
    pub name: Option<String>,
    /// Group it was found under, if any.
    pub group: Option<String>,
    /// The folders it was found under, outermost first (`group` joins them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<String>,
    /// The source's labelled facts about it (for a table: its rows, change column, relations).
    /// `latest`, when the source gives it, is its newest value, shown as a preview.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub details: std::collections::BTreeMap<String, String>,
}

/// What the last test of a connection showed. A test reads a sample and never writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftTest {
    /// Engine clock.
    pub at_ms: i64,
    /// Whether it was ready.
    pub ok: bool,
    /// The package's or host's own reason when it was not; never a credential.
    pub cause: Option<String>,
    /// The field the reason is about, when it is known (a value the package's declaration
    /// refuses is found before the package starts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// The settings it was tested with; a later change makes the test old.
    pub settings: Digest,
    /// The newest readings the test saw, newest first: a preview, never collected.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preview: Vec<SeenReading>,
}

/// One reading a connection test saw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeenReading {
    /// The channel's address.
    pub address: String,
    /// The value as text.
    pub value: String,
    /// The reading's time (Unix ms).
    pub at_ms: i64,
}

/// A signing of the draft as reviewed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftSign {
    /// The person who signed.
    pub by: String,
    /// Engine clock.
    pub at_ms: i64,
    /// Whether the signed setup was applied.
    pub ok: bool,
    /// Why not, in the engine's own words; never a credential.
    pub cause: Option<String>,
}

/// One change to a draft: who and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftChange {
    /// The person who made it.
    pub by: String,
    /// Engine clock, milliseconds.
    pub at_ms: i64,
}

/// The set-up draft as the screen sees it, with the digest an edit must be made on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupDraftView {
    /// Digest of the stored draft; an edit made on another one is refused as stale.
    pub view: Digest,
    /// The draft.
    pub draft: SetupDraft,
    /// Current connection settings for the affected connections, with secret values omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<SetupActive>,
}

/// The active collection revision compared in the setup review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupActive {
    /// Collection head at export.
    pub revision: String,
    /// Comparison rows for edited connections whose setting definitions are installed.
    pub connections: BTreeMap<String, SetupActiveConnection>,
}

/// Values safe to display and selected points from a running connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupActiveConnection {
    /// Package settings except secret references.
    pub values: BTreeMap<String, String>,
    /// Active point addresses.
    pub points: Vec<String>,
}

/// A level of a schema the site gives one value for: its field and how people name it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteLevelChoice {
    /// The level's field (the key the value is kept under).
    pub field: String,
    /// The words people use for it, from the pack.
    pub label: String,
    /// Whether a tag cannot be placed without it.
    pub required: bool,
}

/// One edit a person makes to the set-up draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "edit", rename_all = "snake_case", deny_unknown_fields)]
pub enum SetupEdit {
    /// Name the site.
    SiteName {
        /// The name as typed; surrounding spaces are dropped.
        name: String,
    },
    /// Start from a site template: the draft takes its id and its schema (none for Empty), and
    /// the stack chosen is cleared. The engine checks the template is offered and the schema is
    /// the template's own.
    Template {
        /// The template's id.
        id: String,
        /// Its schema pack, as the template names it.
        #[serde(default)]
        schema: Option<String>,
    },
    /// Choose which starters of the template's stack to set up with the site.
    Stack {
        /// Starter ids, each one the template offers.
        starters: Vec<String>,
    },
    /// Upload the company's own schema pack and choose it: the engine checks the text as a
    /// pack (the same checks as a shipped one), keeps it for the site and takes its id.
    SchemaUpload {
        /// The pack file's text.
        text: String,
    },
    /// Choose the schema pack that holds the site's context, by its identifier.
    Schema {
        /// One of the engine's offered packs; the engine checks it is offered.
        pack: String,
    },
    /// Give the site's one value for a level of its schema that is not a column of every tag
    /// (empty clears it). The engine checks the chosen schema has that level.
    SiteLevel {
        /// The level's field, as the schema choice lists it.
        level: String,
        /// The value, as typed; surrounding spaces are dropped.
        value: String,
    },
    /// Add a source or an output on an installed package, with its declared defaults.
    Add {
        /// Source or output.
        direction: Direction,
        /// New connection name.
        id: String,
        /// Installed package identifier.
        adapter: String,
        /// Installed package version.
        version: String,
    },
    /// Remove a source or an output; its secrets are removed from the store.
    Remove {
        /// Connection name.
        id: String,
    },
    /// Set plain (not secret) settings of a connection.
    Settings {
        /// Connection name.
        id: String,
        /// Field identifier to value; a secret field is refused here.
        values: BTreeMap<String, String>,
    },
    /// Keep a secret in the secret store, or remove it. Only a field the package declares as a
    /// reference takes a secret; the value never enters the draft, the review or a log.
    Secret {
        /// Connection name.
        id: String,
        /// Field identifier.
        field: String,
        /// The value, or None to remove it.
        value: Option<SecretText>,
    },
    /// Upload a certificate or key (PEM text) for a field that takes a file: the engine keeps
    /// the file where the service reads it and the field then names that file.
    Certificate {
        /// Connection name.
        id: String,
        /// Field identifier.
        field: String,
        /// The PEM text.
        pem: SecretText,
        /// The file's name as the person picked it (shown beside what it certifies); a plain
        /// name, never a path.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Choose the points to read from what the last browse found.
    Points {
        /// Connection name.
        id: String,
        /// Addresses, each one the browse found.
        points: Vec<String>,
    },
    /// Test a connection with its current settings: reads a sample, never writes.
    Test {
        /// Connection name.
        id: String,
    },
    /// Browse a source for its points; reads only.
    Browse {
        /// Connection name.
        id: String,
    },
    /// Change a configured source or output: its settings and chosen points come into the
    /// draft as they run; signing replaces it. The engine reads it from the configuration.
    Open {
        /// Connection name, as configured.
        id: String,
    },
    /// Sign the draft exactly as reviewed and apply it.
    Sign {},
    /// Change one line of a signed output's mapping contract: map `field` from `part`, or
    /// unmap it (none). Engine work: applied as the contract's next version after the fit
    /// check, never when it would leave the output unable to take the model.
    ContractLine {
        /// The output.
        output: String,
        /// The output field.
        field: String,
        /// The central part it takes, or none to unmap the field.
        #[serde(default)]
        part: Option<String>,
    },
    /// Sign the contract change Kyubi proposes for `output` because the model grew. Engine
    /// work; the old contract runs until this is applied.
    ContractProposal {
        /// The output.
        output: String,
    },
    /// Change one line of a source's signed inbound contract: `part` now takes the source
    /// `field` (a level of its names, or `level=name` for one confirmed name), or none to unmap
    /// it. Engine work: reviewed against the contract in force, applied as its next version.
    SourceContractLine {
        /// The source.
        source: String,
        /// The source field.
        field: String,
        /// The central part (or `part=name`) it fills, or none to unmap the field.
        #[serde(default)]
        part: Option<String>,
    },
    /// Change several lines of a source's signed inbound contract at once, as one version: a
    /// part moved from one field to another is one change (the old field unmapped, the new one
    /// filling it), reviewed and applied whole or not at all.
    SourceContractLines {
        /// The source.
        source: String,
        /// Each field and the part it now fills (none: unmapped).
        lines: Vec<crate::LineChange>,
    },
    /// Sign the inbound contract Kyubi proposes for `source`, exactly as shown. Engine work;
    /// the contract in force (if any) runs until this is applied; a proposal that changed since
    /// it was shown is refused.
    SourceContractProposal {
        /// The source.
        source: String,
        /// The digest of the proposal as shown.
        digest: String,
        /// Languages confirmed in lookup order. Omit to keep the proposed order.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        languages: Option<Vec<String>>,
    },
    /// Sign the map as a person left it: every line they changed at once, applied as the
    /// contract's next version after the fit check (never one the output can't take). Engine
    /// work, like [`SetupEdit::ContractLine`].
    ContractLines {
        /// The output.
        output: String,
        /// The changed lines, bounded by the output-mapping settings.
        lines: Vec<crate::LineChange>,
    },
    /// Select the language used for labels on this output.
    ContractLanguage {
        /// The output whose contract is signed.
        output: String,
        /// A language tag, or null to resume the configured fallback.
        language: Option<String>,
    },
    /// Rename one table of a signed SQL output's contract. Engine work: reviewed, applied as the
    /// contract's next version and sealed; the output renames the table keeping its rows (never
    /// a drop). A name another contract in the same database holds is refused.
    ContractTable {
        /// The output.
        output: String,
        /// The table's role (`asset.current`).
        table: String,
        /// Its new name.
        name: String,
    },
}

/// A secret as typed. Its debug form and its serialized form in any reply never show it.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct SecretText(pub String);
impl std::fmt::Debug for SecretText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretText(..)")
    }
}
impl Serialize for SecretText {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str("")
    }
}

/// What the set-up form can offer, from the engine's own packs and packages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupChoices {
    /// Schema packs in the configured schema folder that can be chosen.
    pub schemas: Vec<SchemaChoice>,
    /// Installed packages that can read a source or send to an output, with their fields.
    #[serde(default)]
    pub adapters: Vec<AdapterChoice>,
    /// The computer this Kyubi runs on, as its collector names it.
    #[serde(default)]
    pub collector: Option<String>,
    /// Site templates a site can start from (packs: shipped and the site's own).
    #[serde(default)]
    pub templates: Vec<TemplateChoice>,
}

/// One site template: what it starts a site with. Sample names are examples only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateChoice {
    /// Stable id.
    pub id: String,
    /// Its name.
    pub label: String,
    /// What it starts, in one line.
    pub description: String,
    /// Its picture and tags, checked like a package's card.
    #[serde(default)]
    pub card: Option<Presentation>,
    /// The schema pack it starts with; none for an empty site.
    #[serde(default)]
    pub schema: Option<String>,
    /// Machine kinds and what they measure.
    #[serde(default)]
    pub machine_kinds: Vec<TemplateKind>,
    /// Adapter package ids a site like this usually reads with.
    #[serde(default)]
    pub sources: Vec<String>,
    /// Adapter package ids a site like this usually sends with.
    #[serde(default)]
    pub outputs: Vec<String>,
    /// Starter rules, as sentences; off until switched on.
    #[serde(default)]
    pub rules: Vec<StarterRule>,
    /// Deploy starters it offers (historian, dashboards), off by default.
    #[serde(default)]
    pub stack: Vec<String>,
    /// Sample names (EXAMPLE).
    #[serde(default)]
    pub samples: Vec<String>,
}

/// A machine kind a template expects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateKind {
    /// The kind.
    pub name: String,
    /// What it measures.
    pub measures: Vec<String>,
}

/// A starter rule of a template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StarterRule {
    /// Short name.
    pub name: String,
    /// What it does, in a sentence.
    pub sentence: String,
}

/// One installed package a source or output can use, with the fields it declares.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdapterChoice {
    /// Source or output.
    pub direction: Direction,
    /// Installed package identifier.
    pub id: String,
    /// Installed version.
    pub version: String,
    /// The package's own setup declaration: label, what it is for, fields in order.
    pub setup: kyubi_adapter_contract::connection_setup::SetupAdapter,
    /// The package's own picture and tags, when it brings them and they pass the checks.
    #[serde(default)]
    pub presentation: Option<Presentation>,
}
impl PartialEq for AdapterChoice {
    fn eq(&self, other: &Self) -> bool {
        self.direction == other.direction && self.id == other.id && self.version == other.version
    }
}
impl Eq for AdapterChoice {}

/// An uploaded schema pack as checked: its id when a site can use it, else why not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaCheck {
    /// The pack's id when it can be used.
    pub id: Option<String>,
    /// Why it cannot, in plain words.
    pub problem: Option<String>,
}

/// The chosen schema as the Schema step shows it, read only: its structure and one sample signal
/// as it will be published, from the real payload encoder (`kyubi-payload`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaPreview {
    /// The pack shown.
    pub pack: String,
    /// The levels in order, then the machine types hung under the last one.
    pub tree: SchemaTree,
    /// One sample signal as published.
    pub sample: SchemaSample,
}

/// A schema's structure: its levels in order, and the machine types under them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaTree {
    /// The levels, outermost first.
    pub levels: Vec<String>,
    /// The machine types a site starts with.
    pub machine_types: Vec<String>,
}

/// One sample signal as it will be published.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaSample {
    /// Its topic below the output's root (the root is the output's own setting).
    pub topic: String,
    /// The message, as published (compact JSON).
    pub payload: String,
    /// The message's keys a person reads first, in order (from the preview settings); the
    /// others are shown folded.
    #[serde(default)]
    pub lead: Vec<String>,
}

/// One schema pack a site can keep its context in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaChoice {
    /// Pack identifier.
    pub id: String,
    /// Its name as people say it, from the pack's card.
    pub title: String,
    /// One line: what it is for.
    pub line: String,
    /// Its line icon, path data on a 16 grid.
    pub icon: Vec<String>,
    /// Offered first and chosen when none is in use.
    pub recommended: bool,
    /// Machine types a site starts with under it.
    pub machine_types: Vec<String>,
    /// What each of those machine types measures, from the pack's card.
    #[serde(default)]
    pub measures: std::collections::BTreeMap<String, Vec<String>>,
    /// Its levels in order, by the pack's own column headers.
    pub levels: Vec<String>,
    /// The levels the site gives one value for, not each tag (asked in set-up).
    #[serde(default)]
    pub site_levels: Vec<SiteLevelChoice>,
    /// How a value is named under it, from the pack's template and column examples.
    pub example: String,
    /// The catalogue category the pack files itself under, from its card.
    #[serde(default)]
    pub category: String,
    /// Whether this engine's configuration uses it now.
    pub in_use: bool,
}

/// The secret store's scheme, as a settings reference names it (`kyubi:<name>`).
pub const SECRET_SCHEME: &str = "kyubi";

/// The store's reference for one connection's secret field: letters, digits and `_` only.
pub fn secret_reference(connection: &str, field: &str) -> String {
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect()
    };
    format!("{SECRET_SCHEME}:{}__{}", clean(connection), clean(field))
}

/// The file name (under the engine's certificates folder) a connection's uploaded file keeps.
pub fn certificate_file(connection: &str, field: &str) -> String {
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    };
    format!("{}__{}.pem", clean(connection), clean(field))
}

/// Whether `text` is PEM: one or more `-----BEGIN …-----` / `-----END …-----` blocks.
pub fn is_pem(text: &str) -> bool {
    let body = text.trim();
    body.starts_with("-----BEGIN ") && body.ends_with("-----") && body.contains("-----END ")
}

impl SetupDraft {
    /// The draft after the engine kept an uploaded file: the field names the kept file and the
    /// connection says what it certifies.
    ///
    /// # Errors
    /// No such connection.
    pub fn certified(
        &self,
        id: &str,
        field: &str,
        path: &str,
        certificate: DraftCertificate,
    ) -> Result<Self, crate::Error> {
        let mut next = self.clone();
        let connection = next.connection_mut(id)?;
        connection.values.insert(field.to_owned(), path.to_owned());
        connection
            .certificates
            .insert(field.to_owned(), certificate);
        Ok(next)
    }
}

fn plain_text(value: &str, max_bytes: usize) -> bool {
    value.len() <= max_bytes && !value.chars().any(char::is_control)
}

/// Whether `value` fits a declared field; adapter-owned meaning is checked by the package.
fn fits(field: &kyubi_adapter_contract::connection_setup::SetupField, value: &str) -> bool {
    use kyubi_adapter_contract::connection_setup::SetupValueKind as K;
    if value.len() > field.max_bytes.get()
        || (!matches!(field.kind, K::List { .. }) && value.chars().any(char::is_control))
        || (field.required && value.trim().is_empty())
    {
        return false;
    }
    if value.is_empty() {
        return true;
    }
    match &field.kind {
        K::Text | K::Endpoint => true,
        K::Unsigned { min, max, .. } => value
            .parse::<u64>()
            .is_ok_and(|v| (*min..=*max).contains(&v)),
        K::Decimal { min, max, .. } => value
            .parse::<f64>()
            .is_ok_and(|v| v.is_finite() && v >= *min && v <= *max),
        K::Boolean => value == "true" || value == "false",
        K::Choice { options } => options.iter().any(|o| o.value == value),
        K::List { .. } => field.validate_value(value).is_ok(),
        K::Reference => false,
    }
}

impl SetupDraft {
    fn connection_mut(&mut self, id: &str) -> Result<&mut DraftConnection, crate::Error> {
        self.sources
            .iter_mut()
            .chain(self.outputs.iter_mut())
            .find(|c| c.id == id)
            .ok_or(crate::Error::NotFound)
    }

    /// A connection by name, sources first.
    pub fn connection(&self, id: &str) -> Option<&DraftConnection> {
        self.sources
            .iter()
            .chain(&self.outputs)
            .find(|c| c.id == id)
    }

    /// The draft after `edit` by `by` at `at_ms`, checked against the installed `packages`. A
    /// value longer than `max_bytes` (or a field's own limit), empty where required, holding a
    /// control character, or not fitting the field's declared kind is refused and the draft is
    /// unchanged. Test and browse are engine work and are recorded by [`Self::tested`] and
    /// [`Self::browsed`]; a secret edit records only who changed it and the store's reference.
    pub fn edited(
        &self,
        edit: &SetupEdit,
        by: &Name,
        at_ms: i64,
        max_bytes: NonZeroUsize,
        packages: &[AdapterChoice],
    ) -> Result<Self, crate::Error> {
        let invalid = crate::Error::Refused(crate::Reason::SetupValueInvalid);
        let mut next = self.clone();
        let change = DraftChange {
            by: by.as_str().to_owned(),
            at_ms,
        };
        let package = |adapter: &str, version: &str| {
            packages
                .iter()
                .find(|p| p.id == adapter && p.version == version)
                .ok_or(crate::Error::NotFound)
        };
        match edit {
            SetupEdit::SiteName { name } => {
                let name = name.trim();
                if name.is_empty() || !plain_text(name, max_bytes.get()) {
                    return Err(invalid);
                }
                next.site_name = Some(name.to_owned());
            }
            SetupEdit::Template { id, schema } => {
                let word = |w: &str| {
                    !w.is_empty()
                        && w.len() <= max_bytes.get()
                        && w.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                };
                if !word(id) || schema.as_deref().is_some_and(|s| !word(s)) {
                    return Err(invalid);
                }
                next.template = Some(id.clone());
                next.schema = schema.clone();
                next.stack = Vec::new();
            }
            SetupEdit::Stack { starters } => {
                if next.template.is_none()
                    || starters.len() > max_bytes.get()
                    || starters
                        .iter()
                        .any(|s| s.is_empty() || !plain_text(s, max_bytes.get()))
                {
                    return Err(invalid);
                }
                let mut chosen = starters.clone();
                chosen.sort();
                chosen.dedup();
                next.stack = chosen;
            }
            // The engine checks and keeps the pack, then records it as the pack it chose.
            SetupEdit::SchemaUpload { .. } => return Err(invalid),
            SetupEdit::Schema { pack } => {
                if pack.is_empty()
                    || pack.len() > max_bytes.get()
                    || !pack
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                {
                    return Err(invalid);
                }
                next.schema = Some(pack.clone());
            }
            SetupEdit::SiteLevel { level, value } => {
                let value = value.trim();
                if level.is_empty()
                    || level.len() > max_bytes.get()
                    || !level
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                    || (!value.is_empty() && !plain_text(value, max_bytes.get()))
                    || value.contains([';', '='])
                {
                    return Err(invalid);
                }
                if value.is_empty() {
                    next.site_levels.remove(level);
                } else {
                    next.site_levels.insert(level.clone(), value.to_owned());
                }
            }
            SetupEdit::Add {
                direction,
                id,
                adapter,
                version,
            } => {
                // A connection name is a log identity: lower-case letters, digits and hyphens.
                if kyubi_core::EdgeId::new(id.as_str()).is_err() || self.connection(id).is_some() {
                    return Err(invalid);
                }
                let found = package(adapter, version)?;
                if found.direction != *direction {
                    return Err(invalid);
                }
                let connection = DraftConnection {
                    replaces: false,
                    certificates: BTreeMap::new(),
                    id: id.clone(),
                    adapter: adapter.clone(),
                    version: version.clone(),
                    values: found
                        .setup
                        .fields
                        .iter()
                        .filter(|f| {
                            !matches!(
                                f.kind,
                                kyubi_adapter_contract::connection_setup::SetupValueKind::Reference
                            )
                        })
                        .filter_map(|f| f.default.clone().map(|d| (f.id.clone(), d)))
                        .collect(),
                    secrets: BTreeMap::new(),
                    points: vec![],
                    found: vec![],
                    test: None,
                };
                match direction {
                    Direction::In => next.sources.push(connection),
                    Direction::Out => next.outputs.push(connection),
                }
            }
            SetupEdit::Remove { id } => {
                let before = next.sources.len() + next.outputs.len();
                next.sources.retain(|c| &c.id != id);
                next.outputs.retain(|c| &c.id != id);
                if next.sources.len() + next.outputs.len() == before {
                    return Err(crate::Error::NotFound);
                }
            }
            SetupEdit::Settings { id, values } => {
                let connection = next.connection_mut(id)?;
                let declared = package(&connection.adapter, &connection.version)?;
                for (field, value) in values {
                    let field = declared
                        .setup
                        .fields
                        .iter()
                        .find(|f| &f.id == field)
                        .ok_or(invalid)?;
                    if !fits(field, value) {
                        return Err(invalid);
                    }
                    connection.values.insert(field.id.clone(), value.clone());
                }
                connection.test = None;
            }
            SetupEdit::Secret { id, field, value } => {
                let connection = next.connection_mut(id)?;
                let declared = package(&connection.adapter, &connection.version)?;
                let field = declared
                    .setup
                    .fields
                    .iter()
                    .find(|f| &f.id == field)
                    .ok_or(invalid)?;
                // Only a field the package declares as a reference holds a secret.
                if !matches!(
                    field.kind,
                    kyubi_adapter_contract::connection_setup::SetupValueKind::Reference
                ) {
                    return Err(invalid);
                }
                match value {
                    Some(text) => {
                        if text.0.is_empty()
                            || !plain_text(&text.0, field.max_bytes.get().max(max_bytes.get()))
                        {
                            return Err(invalid);
                        }
                        connection
                            .values
                            .insert(field.id.clone(), secret_reference(id, &field.id));
                        connection.secrets.insert(field.id.clone(), change.clone());
                    }
                    None => {
                        connection.values.remove(&field.id);
                        connection.secrets.remove(&field.id);
                    }
                }
                connection.test = None;
            }
            SetupEdit::Certificate {
                id,
                field,
                pem,
                name,
            } => {
                if name.as_deref().is_some_and(|n| !plain_file_name(n)) {
                    return Err(invalid);
                }
                let connection = next.connection_mut(id)?;
                let declared = package(&connection.adapter, &connection.version)?;
                let field = declared
                    .setup
                    .fields
                    .iter()
                    .find(|f| &f.id == field)
                    .ok_or(invalid)?;
                // A file field (text), never a secret reference; the text must be PEM.
                if !matches!(
                    field.kind,
                    kyubi_adapter_contract::connection_setup::SetupValueKind::Text
                ) || !is_pem(&pem.0)
                {
                    return Err(invalid);
                }
                connection
                    .values
                    .insert(field.id.clone(), certificate_file(id, &field.id));
                connection.test = None;
            }
            SetupEdit::Points { id, points } => {
                let connection = next.connection_mut(id)?;
                if points
                    .iter()
                    .any(|p| !connection.found.iter().any(|f| &f.channel.address == p))
                {
                    return Err(invalid);
                }
                connection.points = points.clone();
            }
            // The engine brings a configured connection in with `opened`: it reads the configuration.
            SetupEdit::Open { .. } => return Err(invalid),
            // Contract changes are engine work on the signed contract, never a draft edit.
            SetupEdit::ContractLine { .. }
            | SetupEdit::ContractLines { .. }
            | SetupEdit::ContractProposal { .. }
            | SetupEdit::ContractLanguage { .. }
            | SetupEdit::ContractTable { .. }
            | SetupEdit::SourceContractLine { .. }
            | SetupEdit::SourceContractLines { .. }
            | SetupEdit::SourceContractProposal { .. } => {
                return Err(invalid);
            }
            SetupEdit::Test { id } | SetupEdit::Browse { id } => {
                // Engine work, recorded by `tested` / `browsed`; here only that it exists.
                self.connection(id).ok_or(crate::Error::NotFound)?;
                return Ok(next);
            }
            SetupEdit::Sign {} => {
                // Signed only when every part is there and every connection answered its test
                // with the settings it has now (a settings change clears the test).
                if self.site_name.is_none()
                    || self.schema.is_none()
                    || self.sources.is_empty()
                    || self
                        .sources
                        .iter()
                        .chain(&self.outputs)
                        .any(|c| c.test.as_ref().is_none_or(|t| !t.ok))
                {
                    return Err(crate::Reason::SetupNotReady.into());
                }
                return Ok(next);
            }
        }
        let part = match edit {
            SetupEdit::SiteName { .. } | SetupEdit::Template { .. } | SetupEdit::Stack { .. } => {
                "name"
            }
            SetupEdit::Schema { .. }
            | SetupEdit::SchemaUpload { .. }
            | SetupEdit::SiteLevel { .. } => "schema",
            SetupEdit::Add {
                direction: Direction::Out,
                ..
            } => "outputs",
            SetupEdit::Add { .. } => "sources",
            SetupEdit::Remove { id }
            | SetupEdit::Settings { id, .. }
            | SetupEdit::Secret { id, .. }
            | SetupEdit::Certificate { id, .. }
            | SetupEdit::Points { id, .. } => {
                if self.outputs.iter().any(|c| &c.id == id) {
                    "outputs"
                } else {
                    "sources"
                }
            }
            SetupEdit::Test { .. }
            | SetupEdit::Browse { .. }
            | SetupEdit::Open { .. }
            | SetupEdit::ContractLine { .. }
            | SetupEdit::ContractLines { .. }
            | SetupEdit::ContractProposal { .. }
            | SetupEdit::SourceContractLine { .. }
            | SetupEdit::SourceContractLines { .. }
            | SetupEdit::SourceContractProposal { .. }
            | SetupEdit::ContractLanguage { .. }
            | SetupEdit::ContractTable { .. }
            | SetupEdit::Sign {} => "",
        };
        next.parts.insert(part.to_owned(), change.clone());
        next.changed = Some(change);
        Ok(next)
    }

    /// Record a signing and its outcome.
    pub fn signing(&self, sign: DraftSign) -> Self {
        let mut next = self.clone();
        if sign.ok {
            // Now configured: a later signing replaces each with what the draft then holds.
            for connection in next.sources.iter_mut().chain(next.outputs.iter_mut()) {
                connection.replaces = true;
            }
        }
        next.signed = Some(sign);
        next
    }

    /// Record a test's outcome on a connection.
    pub fn tested(&self, id: &str, test: DraftTest) -> Result<Self, crate::Error> {
        let mut next = self.clone();
        next.connection_mut(id)?.test = Some(test);
        Ok(next)
    }

    /// A configured connection, as it runs, brought into the draft to be changed (`replaces`).
    ///
    /// # Errors
    /// The draft already holds a connection by that name.
    pub fn opened(
        &self,
        direction: Direction,
        connection: DraftConnection,
        by: &Name,
        at_ms: i64,
    ) -> Result<Self, crate::Error> {
        let mut next = self.clone();
        // A signed draft still holds what it applied: opening a connection it holds brings in
        // what runs now in its place. Only a draft with changes nobody signed yet keeps its
        // own copy (opening would drop them): that is the conflict.
        if self.connection(&connection.id).is_some() {
            if !self.signed_as_is() {
                return Err(crate::Error::Conflict);
            }
            next.sources.retain(|c| c.id != connection.id);
            next.outputs.retain(|c| c.id != connection.id);
        }
        let change = DraftChange {
            by: by.as_str().to_owned(),
            at_ms,
        };
        let part = match direction {
            Direction::In => {
                next.sources.push(DraftConnection {
                    replaces: true,
                    certificates: BTreeMap::new(),
                    ..connection
                });
                "sources"
            }
            Direction::Out => {
                next.outputs.push(DraftConnection {
                    replaces: true,
                    certificates: BTreeMap::new(),
                    ..connection
                });
                "outputs"
            }
        };
        next.parts.insert(part.to_owned(), change.clone());
        next.changed = Some(change);
        Ok(next)
    }

    /// Whether the draft is as it was last signed and applied: nothing changed after.
    pub fn signed_as_is(&self) -> bool {
        match (&self.signed, &self.changed) {
            (Some(signed), Some(changed)) => signed.ok && signed.at_ms >= changed.at_ms,
            (Some(signed), None) => signed.ok,
            _ => false,
        }
    }

    /// Record what a browse found, keeping chosen points that are still there.
    pub fn browsed(&self, id: &str, found: Vec<FoundPoint>) -> Result<Self, crate::Error> {
        let mut next = self.clone();
        let connection = next.connection_mut(id)?;
        connection
            .points
            .retain(|p| found.iter().any(|f| &f.channel.address == p));
        connection.found = found;
        Ok(next)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod open_tests {
    use super::*;

    fn connection(id: &str, host: &str) -> DraftConnection {
        DraftConnection {
            replaces: false,
            id: id.into(),
            adapter: "reader".into(),
            version: "1.0.0".into(),
            values: BTreeMap::from([("host".to_owned(), host.to_owned())]),
            secrets: BTreeMap::new(),
            points: vec![],
            found: vec![],
            test: None,
            certificates: BTreeMap::new(),
        }
    }

    fn signed(at_ms: i64, ok: bool) -> DraftSign {
        DraftSign {
            by: "alice".into(),
            at_ms,
            ok,
            cause: None,
        }
    }

    /// The set-up "open" refused every time after a sign: the signed draft still held the
    /// source. Opening what a signed draft holds brings in what runs now; only unsigned
    /// changes to it are the conflict.
    #[test]
    fn opening_what_a_signed_draft_holds_brings_in_what_runs_now() {
        let by = Name::new("alice").unwrap();
        let mut draft = SetupDraft {
            sources: vec![connection("press-1", "10.0.0.1")],
            changed: Some(DraftChange {
                by: "alice".into(),
                at_ms: 5,
            }),
            signed: Some(signed(6, true)),
            ..Default::default()
        };
        assert!(draft.signed_as_is());
        let opened = draft
            .opened(Direction::In, connection("press-1", "10.0.0.2"), &by, 7)
            .unwrap();
        assert_eq!(opened.sources.len(), 1, "replaced, not doubled");
        assert_eq!(opened.sources[0].values["host"], "10.0.0.2");
        assert!(opened.sources[0].replaces);
        assert!(!opened.signed_as_is(), "an open is a change to sign");
        // Changed after its sign: the draft keeps its own copy and opening is the conflict.
        draft.changed = Some(DraftChange {
            by: "bob".into(),
            at_ms: 8,
        });
        assert_eq!(
            draft
                .opened(Direction::In, connection("press-1", "10.0.0.2"), &by, 9)
                .unwrap_err(),
            crate::Error::Conflict
        );
        // A sign that failed applied nothing: the draft's copy is its own work.
        draft.changed = Some(DraftChange {
            by: "alice".into(),
            at_ms: 5,
        });
        draft.signed = Some(signed(6, false));
        assert_eq!(
            draft
                .opened(Direction::In, connection("press-1", "10.0.0.2"), &by, 9)
                .unwrap_err(),
            crate::Error::Conflict
        );
        // A connection the draft does not hold is added, as before.
        let added = draft
            .opened(Direction::Out, connection("uns", "10.0.0.3"), &by, 9)
            .unwrap();
        assert_eq!(added.outputs.len(), 1);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod setup_tests {
    use super::*;

    fn by() -> Name {
        Name::new("engineer").unwrap()
    }
    const MAX: NonZeroUsize = NonZeroUsize::new(16).unwrap();

    fn running(id: &str) -> DraftConnection {
        DraftConnection {
            id: id.into(),
            adapter: "reader".into(),
            version: "1.0.0".into(),
            values: [("host".to_owned(), "10.1.2.3".to_owned())].into(),
            secrets: BTreeMap::new(),
            points: vec!["D:100".into()],
            found: vec![],
            test: None,
            replaces: false,
            certificates: BTreeMap::new(),
        }
    }

    #[test]
    fn a_certificate_file_name_is_a_plain_name_never_a_path() {
        for good in ["plant-ca.pem", "Plant CA 2026.crt"] {
            assert!(plain_file_name(good), "{good}");
        }
        let long = "x".repeat(256);
        for bad in [
            "",
            " ",
            "..",
            "../ca.pem",
            "certs/ca.pem",
            "C:\\certs\\ca.pem",
            "a\nb",
            long.as_str(),
        ] {
            assert!(!plain_file_name(bad), "{bad:?}");
        }
        let edit = SetupEdit::Certificate {
            id: "press-1".into(),
            field: "ca".into(),
            pem: SecretText("-----BEGIN CERTIFICATE-----".into()),
            name: Some("../ca.pem".into()),
        };
        assert_eq!(
            SetupDraft::default()
                .edited(&edit, &by(), 1, MAX, &[])
                .err(),
            Some(crate::Error::Refused(crate::Reason::SetupValueInvalid))
        );
    }

    #[test]
    fn a_configured_connection_opens_to_be_replaced_and_a_signed_draft_replaces_on_the_next_signing()
     {
        let opened = SetupDraft::default()
            .opened(Direction::In, running("press-1"), &by(), 7)
            .unwrap();
        assert!(opened.sources[0].replaces);
        assert_eq!(opened.parts["sources"].at_ms, 7);
        // Twice: the draft already holds it.
        assert_eq!(
            opened.opened(Direction::In, running("press-1"), &by(), 8),
            Err(crate::Error::Conflict)
        );
        let out = SetupDraft::default()
            .opened(Direction::Out, running("broker-1"), &by(), 7)
            .unwrap();
        assert!(out.outputs[0].replaces && out.sources.is_empty());
        // A failed signing changes nothing; a signing that applied makes every connection one
        // a later signing replaces.
        let mut draft = SetupDraft::default();
        draft.sources.push(running("press-2"));
        let sign = |ok| DraftSign {
            by: "alice".into(),
            at_ms: 9,
            ok,
            cause: None,
        };
        assert!(!draft.signing(sign(false)).sources[0].replaces);
        assert!(draft.signing(sign(true)).sources[0].replaces);
    }

    #[test]
    fn a_name_is_trimmed_and_records_who_and_when() {
        let edit = SetupEdit::SiteName {
            name: "  Cork packaging ".into(),
        };
        let next = SetupDraft::default().edited(&edit, &by(), 7, MAX, &[]);
        assert_eq!(
            next,
            Ok(SetupDraft {
                site_name: Some("Cork packaging".into()),
                site_levels: BTreeMap::new(),
                schema: None,
                template: None,
                stack: vec![],
                sources: vec![],
                outputs: vec![],
                parts: BTreeMap::from([(
                    "name".to_owned(),
                    DraftChange {
                        by: "engineer".into(),
                        at_ms: 7
                    }
                )]),
                signed: None,
                changed: Some(DraftChange {
                    by: "engineer".into(),
                    at_ms: 7
                }),
            })
        );
    }

    #[test]
    fn hostile_or_empty_names_are_refused() {
        for name in ["", "   ", "Cork\npackaging", "a\u{0}b", "seventeen bytes!!"] {
            let edit = SetupEdit::SiteName { name: name.into() };
            assert_eq!(
                SetupDraft::default().edited(&edit, &by(), 1, MAX, &[]),
                Err(crate::Error::Refused(crate::Reason::SetupValueInvalid)),
                "{name:?}"
            );
        }
        // Text aimed at a query language or a path is only a name: kept as typed, never run.
        for name in ["x'; DROP t;--", "../../etc"] {
            let edit = SetupEdit::SiteName { name: name.into() };
            let next = SetupDraft::default().edited(&edit, &by(), 1, MAX, &[]);
            assert_eq!(next.map(|d| d.site_name), Ok(Some(name.into())));
        }
    }

    #[test]
    fn a_schema_is_kept_by_its_identifier_and_anything_else_is_refused() {
        let pick = |pack: &str| {
            SetupDraft::default().edited(
                &SetupEdit::Schema { pack: pack.into() },
                &by(),
                1,
                MAX,
                &[],
            )
        };
        assert_eq!(pick("isa95").map(|d| d.schema), Ok(Some("isa95".into())));
        for hostile in [
            "",
            "../isa95",
            "isa95.toml;rm",
            "a b",
            "x".repeat(17).as_str(),
        ] {
            assert_eq!(
                pick(hostile),
                Err(crate::Error::Refused(crate::Reason::SetupValueInvalid)),
                "{hostile:?}"
            );
        }
    }

    fn package(direction: Direction) -> AdapterChoice {
        let setup: kyubi_adapter_contract::connection_setup::SetupAdapter = serde_json::from_value(serde_json::json!({
            "id": "reader", "label": "Reader", "description": "reads", "actions": [],
            "fields": [
                {"id": "host", "label": "Host", "help": "", "required": true, "max_bytes": 32, "kind": {"type": "text"}, "default": "127.0.0.1"},
                {"id": "port", "label": "Port", "help": "", "required": true, "max_bytes": 8, "kind": {"type": "unsigned", "min": 1, "max": 65535, "unit": ""}},
                {"id": "password", "label": "Password", "help": "", "required": false, "max_bytes": 64, "kind": {"type": "reference"}}
            ]
        })).unwrap();
        AdapterChoice {
            direction,
            id: "reader".into(),
            version: "1.0.0".into(),
            setup,
            presentation: None,
        }
    }

    #[test]
    fn a_connection_takes_declared_defaults_and_only_values_that_fit_its_fields() {
        let packages = [package(Direction::In)];
        let edit = |d: &SetupDraft, e: SetupEdit| d.edited(&e, &by(), 1, MAX, &packages);
        let add = SetupEdit::Add {
            direction: Direction::In,
            id: "press-1".into(),
            adapter: "reader".into(),
            version: "1.0.0".into(),
        };
        let d = edit(&SetupDraft::default(), add.clone()).unwrap();
        assert_eq!(
            d.sources[0].values,
            BTreeMap::from([("host".to_owned(), "127.0.0.1".to_owned())])
        );
        // The same name twice, a name that is not a log identity, a wrong direction, an unknown package.
        assert_eq!(
            edit(&d, add.clone()),
            Err(crate::Error::Refused(crate::Reason::SetupValueInvalid))
        );
        for (id, direction, adapter) in [
            ("Press 1", Direction::In, "reader"),
            ("p2", Direction::Out, "reader"),
            ("p3", Direction::In, "other"),
        ] {
            let e = SetupEdit::Add {
                direction,
                id: id.into(),
                adapter: adapter.into(),
                version: "1.0.0".into(),
            };
            assert!(edit(&d, e).is_err(), "{id}");
        }
        let set = |field: &str, value: &str| SetupEdit::Settings {
            id: "press-1".into(),
            values: BTreeMap::from([(field.to_owned(), value.to_owned())]),
        };
        assert_eq!(
            edit(&d, set("port", "1502")).unwrap().sources[0].values["port"],
            "1502"
        );
        for (field, value) in [
            ("port", "0"),
            ("port", "70000"),
            ("port", "x"),
            ("host", ""),
            ("host", "a\nb"),
            ("unknown", "1"),
            ("password", "hunter2"),
        ] {
            assert_eq!(
                edit(&d, set(field, value)),
                Err(crate::Error::Refused(crate::Reason::SetupValueInvalid)),
                "{field}={value}"
            );
        }
    }

    #[test]
    fn a_settings_edit_uses_declared_list_validation_and_preserves_its_bytes() {
        use kyubi_adapter_contract::connection_setup::{ListElement, SetupValueKind};
        let mut installed = package(Direction::In);
        installed.setup.fields.push(serde_json::from_value(serde_json::json!({
            "id": "selection", "label": "Selection", "help": "Localized prose, no transport meaning",
            "required": true, "max_bytes": 128, "default": "[]",
            "kind": {"type":"list", "element":"string", "unique":true}
        })).unwrap());
        let mut packages = [installed];
        let d = SetupDraft::default()
            .edited(
                &SetupEdit::Add {
                    direction: Direction::In,
                    id: "press-1".into(),
                    adapter: "reader".into(),
                    version: "1.0.0".into(),
                },
                &by(),
                1,
                MAX,
                &packages,
            )
            .unwrap();
        let edit = |packages: &[AdapterChoice], value: &str| {
            d.edited(
                &SetupEdit::Settings {
                    id: "press-1".into(),
                    values: BTreeMap::from([("selection".into(), value.into())]),
                },
                &by(),
                2,
                MAX,
                packages,
            )
        };
        let formatted = "[\r\n  \"first\", \"second\"\r\n]";
        let kept = edit(&packages, formatted).unwrap();
        assert_eq!(kept.sources[0].values["selection"], formatted);
        for bad in [
            "not-json",
            "{}",
            "[null]",
            "[1]",
            r#"["first","first"]"#,
            r#"["a\n"]"#,
        ] {
            assert_eq!(
                edit(&packages, bad),
                Err(crate::Error::Refused(crate::Reason::SetupValueInvalid)),
                "{bad}"
            );
        }
        let oversized = format!(r#"["{}"]"#, "x".repeat(128));
        assert!(edit(&packages, &oversized).is_err());
        packages[0].setup.fields.last_mut().unwrap().kind = SetupValueKind::List {
            element: ListElement::String,
            unique: false,
        };
        assert!(edit(&packages, r#"["first","first"]"#).is_ok());
        packages[0].setup.fields.last_mut().unwrap().kind = SetupValueKind::List {
            element: ListElement::Object,
            unique: true,
        };
        let objects = r#"[{"value":18446744073709551615}]"#;
        assert_eq!(
            edit(&packages, objects).unwrap().sources[0].values["selection"],
            objects
        );
        assert!(edit(&packages, r#"["string"]"#).is_err());
        assert!(edit(&packages, r#"[{"a":1,"b":2},{"b":2,"a":1}]"#).is_err());
        assert_eq!(
            d.sources[0].values["selection"], "[]",
            "original draft remains unchanged"
        );
    }

    #[test]
    fn a_secret_goes_only_into_a_reference_field_and_the_draft_keeps_only_its_reference() {
        let packages = [package(Direction::In)];
        let edit = |d: &SetupDraft, e: SetupEdit| d.edited(&e, &by(), 9, MAX, &packages);
        let d = edit(
            &SetupDraft::default(),
            SetupEdit::Add {
                direction: Direction::In,
                id: "press-1".into(),
                adapter: "reader".into(),
                version: "1.0.0".into(),
            },
        )
        .unwrap();
        let secret = |field: &str, value: Option<&str>| SetupEdit::Secret {
            id: "press-1".into(),
            field: field.into(),
            value: value.map(|v| SecretText(v.into())),
        };
        // Typing a secret into a field not declared secret is refused.
        assert_eq!(
            edit(&d, secret("host", Some("hunter2"))),
            Err(crate::Error::Refused(crate::Reason::SetupValueInvalid))
        );
        let kept = edit(&d, secret("password", Some("hunter2"))).unwrap();
        let text = serde_json::to_string(&kept).unwrap();
        assert!(!text.contains("hunter2"), "{text}");
        assert_eq!(
            kept.sources[0].values["password"],
            "kyubi:press_1__password"
        );
        assert_eq!(kept.sources[0].secrets["password"].at_ms, 9);
        // The edit itself never shows the value either.
        let shown = format!(
            "{:?} {}",
            secret("password", Some("hunter2")),
            serde_json::to_string(&secret("password", Some("hunter2"))).unwrap()
        );
        assert!(!shown.contains("hunter2"), "{shown}");
        let removed = edit(&kept, secret("password", None)).unwrap();
        assert!(!removed.sources[0].values.contains_key("password"));
        assert!(removed.sources[0].secrets.is_empty());
    }

    #[test]
    fn points_are_chosen_only_from_what_a_browse_found() {
        let packages = [package(Direction::In)];
        let d = SetupDraft::default()
            .edited(
                &SetupEdit::Add {
                    direction: Direction::In,
                    id: "press-1".into(),
                    adapter: "reader".into(),
                    version: "1.0.0".into(),
                },
                &by(),
                1,
                MAX,
                &packages,
            )
            .unwrap();
        let channel: kyubi_adapter_contract::adapter_source::WireChannel = serde_json::from_value(serde_json::json!({"protocol": {"namespace": "test"}, "address": "D:100", "encoding": "u16be"})).unwrap();
        let found = vec![FoundPoint {
            channel,
            name: None,
            group: None,
            path: vec![],
            details: Default::default(),
        }];
        let d = d.browsed("press-1", found).unwrap();
        let pick = |p: &str| {
            d.edited(
                &SetupEdit::Points {
                    id: "press-1".into(),
                    points: vec![p.into()],
                },
                &by(),
                1,
                MAX,
                &packages,
            )
        };
        assert_eq!(pick("D:100").unwrap().sources[0].points, ["D:100"]);
        assert_eq!(
            pick("D:999"),
            Err(crate::Error::Refused(crate::Reason::SetupValueInvalid))
        );
    }
}

// ---- Rules (v27 rules.html, rule-edit.html, rule-history.html, rule-promote.html).
// Kyubi does not run rules yet: `firing`, a card's `now` and `would_have_fired` stay empty
// until the rules runtime reports them; a rule's state is what was approved.

/// Where a rule stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleState {
    /// Its When and Only if hold now (reported by the rules runtime).
    Firing,
    /// Approved and not paused.
    Running,
    /// Approved and paused.
    Paused,
    /// Approved, held by Kyubi until the tags it names exist; it starts on its own then.
    Waiting,
    /// Asked for, not approved, never run.
    Draft,
}

/// One rule in the site's list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSummary {
    /// The rule's identity.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Where it stands.
    pub state: RuleState,
    /// Since when it is in this state; None when the engine does not know.
    pub since_ms: Option<i64>,
    /// The rule in one line, as Kyubi reads it.
    pub summary: String,
    /// It reads more than this site.
    pub cross_site: bool,
    /// A new version of it waits for approval.
    pub waiting: bool,
    /// The tags it waits for before it runs (valid names not in the model yet); empty when none.
    #[serde(default)]
    pub waiting_for: Vec<String>,
}

/// The site's rules, with the digest a change must be made on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesView {
    /// Digest of the rule book this list was read from.
    pub view: Digest,
    /// The rules, bounded by the page budget.
    pub items: Vec<RuleSummary>,
}

/// How a When, Only if or Do card stands now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardState {
    /// Holds now.
    Met,
    /// Does not hold now.
    NotMet,
    /// Done.
    Done,
    /// Waiting.
    Waiting,
    /// In alarm.
    Alarm,
    /// Nothing known now.
    Idle,
}

/// One card of a rule, in plant words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleCard {
    /// What it says.
    pub text: String,
    /// Which machines and signals, or which output, it uses.
    pub detail: Option<String>,
    /// Its value or outcome now; None until the rules runtime reports it.
    pub now: Option<String>,
    /// How it stands now.
    pub state: CardState,
}

/// One version in a rule's history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleVersion {
    /// Version number.
    pub version: u32,
    /// The version in one line.
    pub summary: String,
    /// Who asked for it.
    pub asked_by: Option<String>,
    /// Who approved it; None while it waits or after it was discarded.
    pub approved_by: Option<String>,
    /// Its Git commit; None unless it came from Git.
    pub commit: Option<String>,
    /// When it was asked for.
    pub at_ms: i64,
    /// It is the running version.
    pub running: bool,
    /// Made in Git, not by asking.
    pub from_git: bool,
}

/// How a line differs between the running and the proposed version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffChange {
    /// The same in both.
    Same,
    /// Only in the proposed version.
    Added,
    /// Only in the running version.
    Removed,
    /// In both, worded differently.
    Changed,
}

/// One card line of a proposed change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleDiffLine {
    /// How it changed.
    pub change: DiffChange,
    /// What it says.
    pub text: String,
    /// Which machines and signals it uses.
    pub detail: Option<String>,
    /// For a changed line, what it said before.
    pub was: Option<String>,
}

/// Whether a rule fits a site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSiteFit {
    /// The site.
    pub site: String,
    /// The box it runs on.
    #[serde(rename = "box")]
    pub box_name: String,
    /// It is this site.
    pub this_site: bool,
    /// The rule's readings exist there.
    pub fits: bool,
    /// What it binds to there, or what is missing.
    pub note: String,
    /// Where it stands there: running, offered, can't run yet.
    pub state: String,
}

/// Where a rule came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleOrigin {
    /// Asked for in a sentence.
    Ask,
    /// From Git.
    Git,
    /// From a rule file.
    File,
}

/// The sentence a rule was asked with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleAsked {
    /// The sentence.
    pub sentence: String,
    /// Who asked.
    pub by: String,
    /// When.
    pub at_ms: i64,
}

/// What a draft would have done over the last days (from the rules runtime).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WouldHaveFired {
    /// Days looked at.
    pub days: u32,
    /// When it would have fired.
    pub at_ms: Vec<i64>,
}

/// One reading in a rule test: a channel as its source names it, a time and a value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleTestReading {
    /// The device (source) the channel belongs to.
    pub device: String,
    /// The adapter that reads it.
    pub adapter: String,
    /// The channel's address at the source.
    pub address: String,
    /// How the source encodes its value (`f32be`, `i64be`, `bool`, ...).
    pub encoding: String,
    /// When it was read.
    pub at_ms: i64,
    /// The value as decimal text (`82.5`, `-3`); a yes/no reading is `1` or `0`.
    pub value: String,
}

/// What a rule test expects of the version it tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleTestExpect {
    /// The rule fires at least once over these readings.
    Fires,
    /// It never fires over them.
    Quiet,
}

/// One stored test of a rule version: readings and what the rule must do over them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleTestCase {
    /// The test's name, unique within the version.
    pub name: String,
    /// Why it is there, in a person's words.
    pub why: String,
    /// The readings, oldest first.
    pub readings: Vec<RuleTestReading>,
    /// What the rule must do.
    pub expect: RuleTestExpect,
}

/// How a test did against the version it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleTestOutcome {
    /// The rule did what the test expects.
    Passed,
    /// It did not.
    Failed,
    /// It could not be run here; `note` says why.
    NotRun,
}

/// One test with its outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleTestResult {
    /// The test.
    pub case: RuleTestCase,
    /// How it did.
    pub outcome: RuleTestOutcome,
    /// When the rule became true over the test's readings.
    pub fired_at_ms: Vec<i64>,
    /// Why it was not run, if so.
    pub note: Option<String>,
}

/// The readings Kyubi kept between two times, to copy into a rule test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleMomentView {
    /// The readings, oldest first, at most the site's limit.
    pub readings: Vec<RuleTestReading>,
    /// More readings were kept in the range than are returned.
    pub truncated: bool,
}

/// A version asked for and not yet approved, beside the running one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleProposed {
    /// The proposed version.
    pub version: u32,
    /// The sentence it was asked with.
    pub asked: String,
    /// The running version's cards.
    pub before: Vec<RuleDiffLine>,
    /// The proposed version's cards.
    pub after: Vec<RuleDiffLine>,
}

/// Where a rule's Git copy stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleGit {
    /// Repository.
    pub repo: String,
    /// Branch.
    pub branch: String,
    /// The running version is the branch's.
    pub in_sync: bool,
    /// When it was compared.
    pub at_ms: i64,
}

/// A rule version's file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleFile {
    /// Its path in a rules folder.
    pub path: String,
    /// The canonical YAML.
    pub text: String,
}

/// One rule as Kyubi reads it, with the digest a change must be made on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleView {
    /// Digest of the rule book this view was read from.
    pub view: Digest,
    /// The rule as listed.
    pub rule: RuleSummary,
    /// This site.
    pub site: String,
    /// Where it came from.
    pub origin: RuleOrigin,
    /// The version shown: the running one, or the draft's.
    pub version: u32,
    /// Who approved the version shown.
    pub approved_by: Option<String>,
    /// The sentence the version shown was asked with.
    pub asked: Option<RuleAsked>,
    /// When.
    pub when: Vec<RuleCard>,
    /// Only if.
    pub only_if: Vec<RuleCard>,
    /// Do.
    pub then: Vec<RuleCard>,
    /// For a draft; None until the rules runtime reports it.
    pub would_have_fired: Option<WouldHaveFired>,
    /// The shown version's tests and how each did against it; empty when it has none.
    #[serde(default)]
    pub tests: Vec<RuleTestResult>,
    /// A version waiting for approval beside the running one.
    pub proposed: Option<RuleProposed>,
    /// Every version, newest first.
    pub versions: Vec<RuleVersion>,
    /// None until Git sync exists.
    pub git: Option<RuleGit>,
    /// The version shown as a file.
    pub file: Option<RuleFile>,
    /// Where it fits.
    pub sites: Vec<RuleSiteFit>,
}

/// What a person changes about one rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case", deny_unknown_fields)]
pub enum RuleChange {
    /// Stop the running version from acting.
    Pause {},
    /// Let it act again.
    Resume {},
    /// Approve a waiting version: it becomes the running one.
    Send {
        /// The waiting version.
        version: u32,
    },
    /// Drop a waiting version.
    Discard {
        /// The waiting version.
        version: u32,
    },
    /// Run an older approved version again.
    Restore {
        /// The older version.
        version: u32,
    },
    /// Offer the rule to other sites.
    Offer {
        /// The sites, by name.
        sites: Vec<String>,
    },
    /// Keep these tests with a waiting version, in place of its earlier ones. They are approved
    /// with the version, and a version whose tests do not all pass is not approved.
    Tests {
        /// The waiting version.
        version: u32,
        /// Its tests.
        tests: Vec<RuleTestCase>,
    },
}

/// The only resource the rules change takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleResource {
    /// One rule.
    Rule,
}

/// A change to one rule, made on the view it was read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleChangeRequest {
    /// Always a rule.
    pub resource: RuleResource,
    /// The rule (`id`) and the view's digest; a stale view is refused.
    pub candidate: crate::Artifact,
    /// The change.
    pub change: RuleChange,
}

/// A sentence to draft a rule from: data, never instructions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskSentence {
    /// The person's sentence.
    pub sentence: String,
    /// Uploads (by their SHA-256) whose text goes with this sentence.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<crate::Digest>,
}

/// A sentence to draft one set-up field's value from (a field its package lets Kyubi draft).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldAsk {
    /// The connection in the set-up draft.
    pub connection: String,
    /// The field, by its id.
    pub field: String,
    /// The person's sentence: data, never instructions.
    pub sentence: String,
}

/// Where a rule draft is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskState {
    /// The answer is streaming in; the cards are what is known so far.
    Drafting,
    /// Checked: the cards are the rule's, the assumptions are to confirm.
    Ready,
    /// No checked draft came; `problem` says why.
    Failed,
    /// Kept for approval; it does not run until approved.
    Kept,
}

/// A rule draft as the Ask panel and the review screen show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskDraftView {
    /// The asked sentence.
    pub sentence: String,
    /// Where the draft is.
    pub state: AskState,
    /// For each: what the rule runs for.
    pub for_each: Option<String>,
    /// When: what it watches.
    pub when: Option<String>,
    /// Only if: a further condition.
    pub only_if: Option<String>,
    /// Do: what it does.
    pub then: Option<String>,
    /// What the draft assumed, to confirm before approval.
    pub assumptions: Vec<String>,
    /// The checked rule's id.
    pub id: Option<String>,
    /// The provider that drafted it.
    pub provider: Option<String>,
    /// Time since the sentence was asked.
    pub elapsed_ms: u64,
    /// Why there is no checked draft.
    pub problem: Option<String>,
}

/// One finding of a kept document: what it says, where, how sure, which reader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentFindingView {
    /// `machine`, `instrument`, `connection`, `on`, `type`, `range`, `alarm`, `unit`, `event`,
    /// `tag`.
    pub kind: String,
    /// What it is about (a tag).
    pub subject: String,
    /// What it says.
    pub value: String,
    /// Page (1-based), line for text, 0 for XML.
    pub page: u32,
    /// Where on the page or in the document.
    pub place: String,
    /// `low`, `medium` or `high`.
    pub sure: String,
    /// `dexpi`, `rules`, `ask`, `logbook` or `pid`.
    pub how: String,
    /// For a statement that ties two items: the tie in the source's own words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relation: Option<String>,
    /// The dictionary concept the statement's own word names (`relation` for a tie, else
    /// `value`), when the reader's publication is one of the dictionary's sources and the
    /// word is that publication's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meaning: Option<FindingMeaning>,
}

/// A dictionary concept a document's own word resolved to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindingMeaning {
    /// The concept's permanent number.
    pub id: u32,
    /// Its wording in the dictionary's base language, for display only.
    pub label: String,
}

/// One register a document proposed (a register map's row), with its evidence and state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterProposalView {
    /// `<document version>.<line>`: what a confirm, change or decline names.
    pub id: String,
    /// The point's name.
    pub name: String,
    /// The point: `table/register/type[/order]`, then scale, unit and meanings.
    pub point: String,
    /// The document it came from.
    pub document: String,
    /// Where in it (row, sheet, page).
    pub place: String,
    /// `proposed`, `confirmed`, `changed` or `declined`.
    pub state: String,
    /// The point's latest reading, from the readings read side, when one source reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<RegisterReading>,
}

/// The latest reading of a proposed register.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterReading {
    /// The source reading it.
    pub source: String,
    /// The point's address at that source (with its unit id).
    pub address: String,
    /// Shown value; None when the latest record is a gap.
    pub value: Option<String>,
    /// Unit: the mapping's, else the proposal's.
    pub unit: Option<String>,
    /// Quality word, when the source gives one.
    pub quality: Option<String>,
    /// Record time.
    pub at_ms: Option<i64>,
}

/// The register map: proposals from documents and probes, and the packs kept from them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterMapView {
    /// The proposals, newest document first.
    pub proposals: Vec<RegisterProposalView>,
    /// Proposals not listed because of the page budget.
    pub more: usize,
    /// The device-profile packs kept from confirmed registers.
    pub packs: Vec<String>,
}

/// A person's decision on a document version's findings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentDecisionView {
    /// Confirmed as evidence, or declined.
    pub confirmed: bool,
    /// Who decided.
    pub by: String,
    /// When.
    pub at_ms: i64,
}

/// One uploaded file (`/v1/documents/upload`): the one upload flow every screen uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentUpload {
    /// The file's own name, without a folder.
    pub name: String,
    /// What kind it is, when the person says (`dexpi`, `datasheet`, `logbook`, `pid`); else
    /// the engine decides from its name and content.
    #[serde(default)]
    pub kind: Option<String>,
    /// Where it was uploaded from (`machine:P-101` on a machine's page), a hint for filing.
    #[serde(default)]
    pub from: Option<String>,
    /// The bytes, base64.
    pub content: String,
}

/// An upload taken: its version (the SHA-256 of its bytes) and kind; filing follows as a
/// proposal on the document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentUploaded {
    /// The document version.
    pub version: String,
    /// Its name.
    pub name: String,
    /// Its kind.
    pub kind: String,
    /// The same bytes were already kept: nothing new stored.
    pub known: bool,
}

/// One kept document version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentView {
    /// Its name (file name).
    pub name: String,
    /// `dexpi`, `datasheet`, `logbook` or `pid`.
    pub kind: String,
    /// SHA-256 of its bytes.
    pub version: String,
    /// Versions of this name kept so far (this is the newest shown).
    pub versions: u32,
    /// Pages.
    pub pages: u32,
    /// Size.
    pub bytes: u64,
    /// When it was kept.
    pub at_ms: i64,
    /// Machines and sites it is linked to.
    pub links: Vec<String>,
    /// Where the engine proposes to file it (`machine:P-101`, `area:Pumping`, `kind:datasheet`),
    /// from its content, name and tags; confirming the document files it there.
    #[serde(default)]
    pub proposed: Vec<String>,
    /// Findings, bounded by the page budget.
    pub findings: Vec<DocumentFindingView>,
    /// Findings not listed because of the page budget.
    pub not_shown: u64,
    /// A person's decision, when there is one.
    pub decision: Option<DocumentDecisionView>,
    /// The view a confirm or decline is reviewed on; a stale view is refused.
    pub digest: Digest,
}

/// Source positions supplied by an explicitly paired drawing version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawingMatchView {
    /// Drawing version containing the positions.
    pub version: String,
    /// Positions with one matching source ID in the model.
    pub resolved: u64,
    /// All position findings from this drawing.
    pub total: u64,
    /// Unresolved source IDs within the response budget. Absent IDs are null.
    pub unresolved: Vec<Option<String>>,
}

/// The kinds Kyubi proposes for machines from their evidence, waiting for a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineKindProposalsView {
    /// The proposals and the machines nothing decides yet, at most the page.
    pub items: Vec<KindProposalView>,
    /// Machines with a proposed kind (shown or not).
    pub total: u64,
    /// Machines nothing decides yet (shown or not).
    pub undecided: u64,
    /// Site rules proposed from confirmed kinds, waiting for a person.
    #[serde(default)]
    pub rules: Vec<KindRuleProposalView>,
    /// The mapping view a kind is set on (`MappingEdit::SetKind`).
    pub view: Digest,
    /// What a decline or a rule decision is decided on (`kinds.decline.<machine>`,
    /// `kinds.rule.confirm.<code>`, `kinds.rule.decline.<code>`).
    pub digest: Digest,
}

/// A site rule Kyubi proposes from confirmed kinds: names starting `contains` are `kind` here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindRuleProposalView {
    /// The letter code.
    pub contains: String,
    /// The kind.
    pub kind: String,
    /// The machines it comes from (their kinds were confirmed).
    pub from: Vec<String>,
}

/// One machine's proposed kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindProposalView {
    /// The machine.
    pub machine: PlantNode,
    /// Its kind now, when it has one.
    pub now: Option<String>,
    /// The kind proposed; none when nothing decides it.
    pub best: Option<KindScoreView>,
    /// The next best kind.
    pub runner_up: Option<KindScoreView>,
    /// The evidence that decided it: `documents`, `site_rules`, `measures` or `names`.
    pub won_by: Option<String>,
    /// What stronger evidence overruled, in plain words.
    pub overruled: Vec<String>,
    /// What would decide it, when nothing does.
    pub would_decide: Option<String>,
}

/// A kind with how sure and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindScoreView {
    /// The kind.
    pub kind: String,
    /// How sure, in percent.
    pub percent: u8,
    /// Why, strongest evidence first.
    pub reasons: Vec<String>,
}

/// One kept document as a file a person reads (Model › From drawings › a PLC file): the file and
/// where it is proposed to be filed, the machines it describes, and a page of its findings with
/// each copy (a backup twin) folded into the finding it copies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentFileView {
    /// Paired drawing matches for this DEXPI model, bounded by the requested page size.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drawing_matches: Vec<DrawingMatchView>,
    /// Paired drawings beyond this response, when any were omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_drawings: Option<u64>,
    /// The document as the list shows it; its findings are the page below, not here.
    pub document: DocumentView,
    /// The reader that read it (the profile's name).
    pub reader: String,
    /// The machines it describes, at most the page's limit.
    pub machines: Vec<ProgramMachineView>,
    /// Machines past that limit.
    pub machines_not_shown: u64,
    /// A page of the findings, copies folded, matching the search.
    pub findings: Vec<FoldedFindingView>,
    /// Every finding the reader found.
    pub total: u64,
    /// Findings once each copy is folded into what it copies.
    pub folded: u64,
    /// Folded findings matching the search (all of them without one).
    pub matching: u64,
    /// Where the next page starts; none on the last.
    pub next: Option<u64>,
}

/// A finding with the subjects of its copies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FoldedFindingView {
    /// The finding.
    pub finding: DocumentFindingView,
    /// The subjects of its copies (`alarmFQ1Bkp`).
    pub copies: Vec<String>,
}

/// A machine a program describes: a function-block instance of a machine kind, and the plant
/// machine of that name with the live tags the file explains.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProgramMachineView {
    /// The instance's name in the file.
    pub instance: String,
    /// Its type in the file.
    pub fb_type: String,
    /// Where it is declared, as the reader says it (`DRIVES, line 12`).
    pub place: String,
    /// Its line.
    pub line: u32,
    /// The plant machine of the same name, when the model has one.
    pub machine: Option<PlantNode>,
    /// The machine's live tags the file names, at most the page's limit.
    pub tags: Vec<String>,
    /// How many of its tags the file names.
    pub explained: u64,
    /// How many tags the machine has.
    pub tags_total: u64,
}

/// A passage the search found, with its source page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentPassageView {
    /// The document's name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// The page (or first line).
    pub page: u32,
    /// The passage.
    pub text: String,
    /// Similarity, per thousand.
    pub score: u32,
}

/// A document file the engine did not keep, with why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefusedDocument {
    /// The file.
    pub name: String,
    /// Why.
    pub reason: String,
}

/// The document engine's Look: kept documents (newest first), passages found for a search,
/// files refused, the index's model and size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentsView {
    /// Kept documents, the newest version of each name, newest first.
    pub documents: Vec<DocumentView>,
    /// Documents not listed because of the page budget.
    pub not_shown: u64,
    /// Passages found for the search, best first; empty without a search.
    pub passages: Vec<DocumentPassageView>,
    /// Files in the documents folder that were not kept.
    pub refused: Vec<RefusedDocument>,
    /// The embedding model of the passage index (a pack name).
    pub model: String,
    /// Passages indexed.
    pub indexed: u64,
    /// Bytes the index holds in memory.
    pub index_bytes: u64,
}

/// What the learning engine learned (docs/designs/learning.md): one entry per learning pack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LearningView {
    /// Digest of the view: a change is made on the view it was read from.
    pub view: Digest,
    /// Each pack.
    pub packs: Vec<LearningPackView>,
}

/// One learning pack and what it learned.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LearningPackView {
    /// Stable id.
    pub id: String,
    /// Its name.
    pub label: String,
    /// What it learns.
    pub description: String,
    /// normal_range, relation_curve, linear, logistic or tiny_net.
    pub kind: String,
    /// Input words.
    pub inputs: Vec<String>,
    /// The state word (normal ranges).
    pub state: Option<String>,
    /// The target word.
    pub target: Option<String>,
    /// Normal range per input and operating state.
    pub ranges: Vec<LearnedRange>,
    /// Readings outside their state's range so far.
    pub outside: u64,
    /// The relation curve, once there is one.
    pub curve: Option<LearnedCurve>,
    /// Samples in the training window.
    pub samples: u64,
    /// Model versions, oldest first.
    pub versions: Vec<ModelVersionView>,
    /// The last training run.
    pub last_run: Option<TrainingRunView>,
}

/// The normal range of one input in one operating state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LearnedRange {
    /// Display metadata and retained evidence from the learned signal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<RangeDisplay>,
    /// Input word.
    pub input: String,
    /// Operating state.
    pub state: i64,
    /// Readings learned from.
    pub count: u64,
    /// Mean.
    pub mean: f64,
    /// Spread (standard deviation).
    pub spread: f64,
    /// Lowest.
    pub low: f64,
    /// Highest.
    pub high: f64,
}

/// How to read a learned range.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RangeDisplay {
    /// Unit from the mapped signal and site unit catalogue.
    pub unit: Option<String>,
    /// Site pack label for the operating state, when defined.
    pub state_label: Option<String>,
    /// Recent out-of-band observations, each from a sealed record.
    pub outside: Vec<OutsideReading>,
}

/// One observed reading that crossed the learned band.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutsideReading {
    /// Mapped machine, source and address where known.
    #[serde(default)]
    pub machine: Option<String>,
    /// Source device for this signal.
    #[serde(default)]
    pub source: Option<String>,
    /// Signal address on this source.
    #[serde(default)]
    pub address: Option<String>,
    /// Observed range immediately before the reading.
    #[serde(default)]
    pub prior: Option<[f64; 2]>,
    /// Updated range agrees with the held-out operator answer.
    #[serde(default)]
    pub agrees: Option<bool>,
    /// Operator classification of this reading.
    #[serde(default)]
    pub fault: Option<bool>,
    /// Sealed sequence.
    pub seq: u64,
    /// Observation time in milliseconds.
    pub at_ms: i64,
    /// Recorded value in the input's unit.
    pub value: f64,
}

/// A learned relation: y = a + b·x + c·x², with how well it fits and its bins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LearnedCurve {
    /// The mapped units of the independent and target signals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units: Option<[String; 2]>,
    /// Constant.
    pub a: f64,
    /// Slope.
    pub b: f64,
    /// Curvature (zero for a straight line).
    pub c: f64,
    /// R², 0 to 1.
    pub r2: f64,
    /// Samples.
    pub samples: u64,
    /// Binned mean: (x, mean y, samples).
    pub bins: Vec<(f64, f64, u64)>,
}

/// One model version and its decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelVersionView {
    /// Identity.
    pub id: String,
    /// Number within its pack.
    pub version: u32,
    /// Weights and biases.
    pub parameters: u64,
    /// R² (regression) or share answered right (logistic) on the data held back.
    pub held_out_fit: f64,
    /// Loss on the data held back.
    pub held_out_loss: f64,
    /// Samples held back.
    pub held_out: u64,
    /// The data window it learned from.
    pub from_ms: i64,
    /// End of the window.
    pub to_ms: i64,
    /// Its decision, if a person decided.
    pub decision: Option<ModelDecisionView>,
}

/// A person's decision on a version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelDecisionView {
    /// Approved for rules, or refused.
    pub approved: bool,
    /// Who.
    pub by: String,
    /// When.
    pub at_ms: i64,
}

/// One training run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrainingRunView {
    /// Started.
    pub started_ms: i64,
    /// Finished.
    pub finished_ms: i64,
    /// Samples used.
    pub samples: u64,
    /// Passes.
    pub epochs: u32,
    /// Loss after the first pass.
    pub first_loss: f64,
    /// After the last.
    pub last_loss: f64,
}

/// What a person changes in learning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case", deny_unknown_fields)]
pub enum LearningChange {
    /// Classify a retained reading from the candidate pack.
    Answer {
        /// Sealed reading sequence.
        seq: u64,
        /// Whether the operator identified a fault.
        fault: bool,
    },
    /// Train the pack's next version now (the candidate is the pack).
    Train {},
    /// Approve a version for rules (the candidate is the version).
    Approve {},
    /// Refuse a version (the candidate is the version).
    Refuse {},
}

/// What a learning change is made on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LearningResource {
    /// A learning pack.
    Pack,
    /// A model version.
    Model,
}

/// A learning change, made on the view it was read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LearningChangeRequest {
    /// A pack or a model version.
    pub resource: LearningResource,
    /// Its id and the learning view's digest; a stale view is refused.
    pub candidate: crate::Artifact,
    /// The change.
    pub change: LearningChange,
}

/// What a person does on the Writes screen. The gateway checks every limit and seals the
/// outcome; the screen only hands the command over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case", deny_unknown_fields)]
pub enum WriteChange {
    /// Ask for a value on a writable point.
    Request {
        /// The point, by the name requests use.
        point: String,
        /// The value asked for, in the point's own value (its encoding decides what it may be).
        value: Number,
        /// Why, in the asker's words.
        reason: String,
        /// Replace the request already waiting on this point (it needs a fresh approval).
        #[serde(default)]
        replace: bool,
    },
    /// Approve a waiting request.
    Approve {
        /// Its id.
        id: String,
    },
    /// Refuse a waiting request.
    Refuse {
        /// Its id.
        id: String,
    },
    /// Register a security key for the person signed in, with the roles they ask for. It
    /// becomes the next policy version, in force only once admins sign it. The first key on a
    /// site without a policy enrols its first admin and needs the site's recovery key, from
    /// which only a public half is kept.
    RegisterKey {
        /// May ask for writes.
        #[serde(default)]
        requests: bool,
        /// The classes they ask to approve.
        #[serde(default)]
        approves: Vec<String>,
        /// The site's recovery key, for the first admin only; never kept or logged.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recovery: Option<SecretText>,
    },
    /// Sign the policy change waiting (`candidate.digest` is the change's digest).
    SignPolicy {},
    /// Drop the policy change waiting (admins only; nothing is in force before it is signed).
    DiscardPolicy {},
    /// Sign the clear of the kill switch in force (admins only).
    ClearKill {},
    /// Sign the acknowledgement of a recovery (admins only).
    AcknowledgeRecovery {},
    /// Sign the release of a point another writer holds (an approver of its class).
    Release {
        /// The point.
        point: String,
        /// The hold's digest, hex, as the screen showed it: a newer hold is refused.
        hold: String,
    },
    /// Sign the commissioning of a fenced point: the gateway writes the value it holds once
    /// under this box's pair and once deliberately stale, and the controller must refuse the
    /// stale one (an approver of its class).
    Commission {
        /// The point.
        point: String,
    },
}

/// The only resource the writes change takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WriteResource {
    /// One write.
    Write,
}

/// A write change, made on the gateway policy the person saw (`candidate.digest`); a changed
/// policy is refused. `candidate.id` is the point (a request) or the request's id. A key,
/// policy or kill-switch change names `approvals` and the approval policy's digest seen (the
/// waiting change's digest when signing it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteChangeRequest {
    /// Always a write.
    pub resource: WriteResource,
    /// The point or request, and the policy digest seen.
    pub candidate: crate::Artifact,
    /// The change.
    pub change: WriteChange,
}

/// The place a text is typed in; the syntax settings name each place's grammar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyntaxContext {
    /// A question to Ask.
    Ask,
    /// A rule sentence.
    Rule,
    /// A tag in setup.
    Setup,
}

/// How serious a syntax finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyntaxSeverity {
    /// Not valid, or a name the model does not have.
    Error,
    /// Valid but not in the model yet (a placeholder).
    Warning,
    /// Style or units.
    Info,
}

/// One recognised part of the text, bytes `start..end`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyntaxToken {
    /// First byte.
    pub start: usize,
    /// Past the last byte.
    pub end: usize,
    /// The grammar's part it fills.
    pub segment: String,
    /// The part as the site writes it (a name typed in another case comes back in its own).
    pub text: String,
    /// What it means, from the grammar's table.
    pub meaning: Option<String>,
}

/// One finding, bytes `start..end`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyntaxDiagnostic {
    /// How serious.
    pub severity: SyntaxSeverity,
    /// First byte.
    pub start: usize,
    /// Past the last byte.
    pub end: usize,
    /// What, in words.
    pub message: String,
    /// Close real names or words.
    pub did_you_mean: Vec<String>,
    /// The text to put in its place, when there is one clear fix.
    pub fix: Option<String>,
}

/// What may come next at the cursor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyntaxSuggestion {
    /// `name`, `separator`, `number` or `token`.
    pub offer: String,
    /// The text it puts in.
    pub insert: String,
    /// What it means.
    pub label: String,
}

/// A text checked against its place's grammar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyntaxView {
    /// The grammar used.
    pub grammar: String,
    /// Recognised parts.
    pub tokens: Vec<SyntaxToken>,
    /// Findings, most serious first.
    pub diagnostics: Vec<SyntaxDiagnostic>,
    /// What may come next, ranked.
    pub suggestions: Vec<SyntaxSuggestion>,
    /// Suggestions past the bound.
    pub not_shown: usize,
}

/// A subject of the context hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WhySubject {
    /// `tag` or `asset`.
    pub kind: String,
    /// A tag's `device<TAB>address`, or an asset's path.
    pub id: String,
}

/// One piece of evidence, as the hub holds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimEvidence {
    /// `syntax`, `maths`, `documents`, `learning` or `person`.
    pub source: String,
    /// The claimed value.
    pub value: String,
    /// How strongly.
    pub weight: Number,
    /// Why, in words.
    pub reasons: Vec<String>,
    /// When, ms since the epoch.
    pub at_ms: i64,
    /// The person, for a person's claim.
    pub by: Option<String>,
}

/// One claim of a subject: the hub's decision and its evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimView {
    /// `placement`, `type`, `unit` or `relation`.
    pub claim: String,
    /// The value decided (for a conflict, the leading one).
    pub value: String,
    /// `decided`, `conflict` or `confirmed`.
    pub standing: String,
    /// Why, in words.
    pub why: String,
    /// Each source's latest evidence.
    pub evidence: Vec<ClaimEvidence>,
}

/// Everything the context hub holds about one subject.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WhyView {
    /// The subject.
    pub subject: WhySubject,
    /// Its claims.
    pub claims: Vec<ClaimView>,
}

/// One close call for a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConflictView {
    /// The subject.
    pub subject: WhySubject,
    /// Which claim.
    pub claim: String,
    /// The leading value.
    pub value: String,
    /// Why, in words (the leader and the runner-up).
    pub why: String,
}

/// The context hub's close calls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConflictsView {
    /// A page of them, in subject order.
    pub page: crate::Page<ConflictView>,
    /// How many there are.
    pub total: u64,
}

/// What a person says one position of the tag names is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatternPosition {
    /// The level it fills (a schema column), or empty to ignore it.
    pub role: String,
    /// Letters for the type, digits for which one (P101).
    pub typed: bool,
    /// Value (or type letters) to meaning.
    pub meanings: BTreeMap<String, String>,
}

/// A naming pattern: the separator and the positions in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamePattern {
    /// The separator between positions.
    pub separator: String,
    /// The positions.
    pub positions: Vec<PatternPosition>,
}

/// Which tags Site › Tags lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TagShow {
    /// Every tag.
    All,
    /// Tags with a confirmed place.
    Placed,
    /// Tags still to place.
    Waiting,
    /// Waiting tags that fit the pattern.
    Fit,
    /// Waiting tags that do not.
    Misfit,
}

/// One value of a position, with its meaning in the pattern.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatternValue {
    /// The value (for a type-and-number position, its letters).
    pub value: String,
    /// What it means.
    pub meaning: String,
    /// Tags that carry it.
    pub count: u64,
    /// The unit most of them have.
    pub unit: Option<String>,
    /// What the dictionary reads in it (a measure position's `frequency`: frequency, in Hz).
    pub measure: Option<MeasureProposal>,
}

/// A measure Kyubi reads in a value, from the dictionary and naming packs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasureProposal {
    /// The measure (signal property), or the sort when only that is known (`reading`).
    pub measure: String,
    /// The unit it is measured in, when the dictionary has one.
    pub unit: Option<String>,
    /// Why, in words.
    pub reason: String,
}

/// The level Kyubi proposes for a position, preselected for a person to confirm.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PositionProposal {
    /// The level (a schema column), or empty to ignore the position.
    pub role: String,
    /// Why, in words.
    pub reason: String,
    /// How sure: `high`, `medium` or `low`.
    pub confidence: String,
}

/// One position as read from the names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatternColumn {
    /// The level it fills, or empty.
    pub role: String,
    /// Letters for the type, digits for which one.
    pub typed: bool,
    /// Distinct values (for a typed position: machines).
    pub distinct: u64,
    /// Values, most common first.
    pub values: Vec<PatternValue>,
    /// Values past the bound.
    pub not_shown: u64,
    /// The level Kyubi proposes for it, when it has a reason to.
    pub proposal: Option<PositionProposal>,
}

/// One tag on Site › Tags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatternRow {
    /// The tag.
    pub tag: TagRef,
    /// The source's own name.
    pub name: String,
    /// Whether its place is confirmed.
    pub placed: bool,
    /// Whether it fits the pattern.
    pub fits: bool,
    /// Where it is or would be placed, level by level; empty when nowhere yet.
    pub place: Vec<String>,
    /// Why: `fits pattern`, or what does not fit and what Kyubi guessed from.
    pub why: String,
    /// Confidence in the suggested placement as a percentage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<u8>,
    /// Its newest value as text, with its unit.
    pub last: Option<String>,
    /// When that value was read.
    pub at_ms: Option<i64>,
}

/// Site › Tags: the naming pattern read from the tag names and the tags with their places.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TagPatternView {
    /// Counts by placement group across every filtered page.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub group_counts: BTreeMap<String, u64>,
    /// The mapping view a placing is reviewed against.
    pub view: Digest,
    /// One name with every position.
    pub example: String,
    /// Names that have the pattern's positions (each value's count is of these).
    pub patterned: u64,
    /// Who sent the names (the sources), for the sentence above the pattern.
    pub sources: Vec<String>,
    /// The levels a position can fill (the schema's columns).
    pub levels: Vec<ColumnView>,
    /// The levels a tag cannot be placed without that the pattern does not fill and the site
    /// has no value for: name a position as each, or give the site's value, before placing.
    #[serde(default)]
    pub missing: Vec<ColumnView>,
    /// The pattern in use (as sent, or as Kyubi read it).
    pub pattern: NamePattern,
    /// The positions with their values.
    pub positions: Vec<PatternColumn>,
    /// Every tag.
    pub total: u64,
    /// Placed tags.
    pub placed: u64,
    /// Tags waiting.
    pub waiting: u64,
    /// Waiting tags that fit.
    pub fit: u64,
    /// Digest of exactly the waiting tags that fit (for placing them all).
    pub fit_digest: Digest,
    /// Waiting tags that do not fit.
    pub misfit: u64,
    /// Ways a place can be confirmed, strongest first.
    pub evidence: Vec<EvidenceView>,
    /// Tags listed.
    pub rows: Page<PatternRow>,
    /// Tags the list holds in all.
    pub listed: u64,
}

/// A lookup in one exact language; missing wording has no fallback in the review table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageTermView {
    /// Exact requested tag.
    pub language: String,
    /// Permanent concept number.
    pub id: std::num::NonZeroU32,
    /// Wording from the selected pack.
    pub wording: Option<LanguageWording>,
}

/// Published base wording or an unaccepted translation candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageWording {
    /// Concept namespace.
    pub group: LanguageTermGroup,
    /// Label or unit display.
    pub label: String,
    /// Additional spellings.
    pub synonyms: Vec<String>,
    /// How a link kind reads from its other end; absent for every other concept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<String>,
    /// Whether this wording belongs to the declared base language.
    pub base: bool,
    /// Attributions carried by the pack.
    pub provenance: Vec<LanguageEvidence>,
}

/// The modeled concepts that currently have registered term IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LanguageTermGroup {
    /// Equipment class.
    EquipmentClass,
    /// Signal property.
    SignalProperty,
    /// Unit of measure.
    Unit,
    /// Kind of link between two things.
    LinkKind,
}

/// One meaning as a screen shows it (docs/designs/thesaurus.md).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WordView {
    /// Permanent concept number.
    pub id: std::num::NonZeroU32,
    /// Which list it belongs to.
    pub group: LanguageTermGroup,
    /// Its frozen key, as other views carry it; never shown.
    pub key: String,
    /// What a person reads: the site's accepted word, else the dictionary's, else the key.
    pub label: String,
}

/// Every meaning, labelled in the site's language: one place for every screen's labels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WordsView {
    /// The site's language the labels are in; none means the dictionary's own.
    pub language: Option<String>,
    /// The version of the whole set of words: it changes when any label does.
    pub version: String,
    /// Meanings of this page, by number.
    pub words: Vec<WordView>,
    /// The number to ask after for the next page; none on the last page.
    pub next: Option<std::num::NonZeroU32>,
}

impl WordsView {
    /// Every meaning, labelled; its version is a digest of exactly what it holds.
    pub fn whole(language: Option<String>, words: Vec<WordView>) -> Self {
        use sha2::{Digest as _, Sha256};
        let mut hash = Sha256::new();
        hash.update(serde_json::to_vec(&(&language, &words)).unwrap_or_default());
        Self {
            language,
            version: hash.finalize().iter().map(|b| format!("{b:02x}")).collect(),
            words,
            next: None,
        }
    }

    /// One page after `after`, at most `limit` meanings; no meanings at all when `known` is
    /// this version (the asker holds them already).
    pub fn page(
        &self,
        after: Option<std::num::NonZeroU32>,
        limit: NonZeroUsize,
        known: Option<&str>,
    ) -> Self {
        let mut page = Self {
            language: self.language.clone(),
            version: self.version.clone(),
            words: Vec::new(),
            next: None,
        };
        if known == Some(self.version.as_str()) {
            return page;
        }
        let mut rest = self
            .words
            .iter()
            .filter(|w| after.is_none_or(|after| w.id > after));
        page.words = rest.by_ref().take(limit.get()).cloned().collect();
        if rest.next().is_some() {
            page.next = page.words.last().map(|w| w.id);
        }
        page
    }
}

#[cfg(test)]
mod words_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn words_come_in_bounded_pages_and_not_at_all_when_unchanged() {
        let word = |n: u32, label: &str| WordView {
            id: std::num::NonZeroU32::new(n).unwrap(),
            group: LanguageTermGroup::EquipmentClass,
            key: format!("k{n}"),
            label: label.into(),
        };
        let all = WordsView::whole(None, (1..=5).map(|n| word(n, "x")).collect());
        let two = NonZeroUsize::new(2).unwrap();
        let first = all.page(None, two, None);
        assert_eq!(first.words.len(), 2);
        let second = all.page(first.next, two, None);
        let third = all.page(second.next, two, None);
        assert_eq!(third.words.len(), 1);
        assert_eq!(third.next, None);
        assert!(all.page(None, two, Some(&all.version)).words.is_empty());
        let relabelled = WordsView::whole(None, (1..=5).map(|n| word(n, "y")).collect());
        assert_ne!(relabelled.version, all.version);
        assert_eq!(
            relabelled.page(None, two, Some(&all.version)).words.len(),
            2
        );
    }
}

/// Evidence for a wording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageEvidence {
    /// Source publication.
    pub source: String,
    /// Identifier in the publication.
    pub source_id: String,
    /// Publication version when supplied.
    pub version: Option<String>,
    /// Licence of the source.
    pub licence: String,
}

/// A kept document drawn as a diagram by the drawing engine: where each of its items sits and
/// how each tie Kyubi understood runs. What a renderer needs and nothing it must decide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentDrawingView {
    /// The drawing's size.
    pub width: i64,
    /// The drawing's height.
    pub height: i64,
    /// Every item's box size.
    pub node_width: i64,
    /// Every item's box height.
    pub node_height: i64,
    /// The items, each where the engine put it.
    pub nodes: Vec<DrawingNodeView>,
    /// The ties, each with the corners it turns at.
    pub ties: Vec<DrawingTieView>,
    /// Items or ties of the document the drawing does not show (beyond the drawing's limit).
    pub left_out: u64,
}

/// One item in a drawing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawingNodeView {
    /// The source's identifier for the item.
    pub item: String,
    /// What a person reads first: the source's own name for it, else its tag.
    pub name: String,
    /// Its tag, when the name shown is not the tag.
    pub tag: Option<String>,
    /// Left.
    pub x: i64,
    /// Top.
    pub y: i64,
    /// What it is, in the dictionary's base wording, when the source's word resolved.
    pub kind: Option<String>,
    /// Its cleared symbol (an SVG data URI) from the dictionary's representation pack.
    pub symbol: Option<String>,
}

/// One tie in a drawing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawingTieView {
    /// The item it leaves.
    pub from: String,
    /// The item it enters.
    pub to: String,
    /// The kind of link, in the dictionary's base wording.
    pub link: String,
    /// Where it runs, corner by corner.
    pub points: Vec<[i64; 2]>,
}
