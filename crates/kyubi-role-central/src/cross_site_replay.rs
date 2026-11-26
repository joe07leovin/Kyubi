//! Offline, read-only rehearsal of the configured relationship over verified copies.
use super::cross_site::{self, Endpoint, Expectation, Observation, SiteFrontier};
use anyhow::{Context as _, ensure};
use kyubi_base::role::Context;
use kyubi_core::{ChainHead, ChannelId, EdgeId, LogId, TimestampMs};
use kyubi_engine_api::{Digest, Name};
use kyubi_rules_contract::rules::{
    ActionRequest, BindingId, Bytes, Episode, InstanceKey, RuleId, RulesRecord, SiteId, WindowKey,
    action_id,
};
use serde::Deserialize;
use serde_json::json;
use std::{
    num::{NonZeroU32, NonZeroU64, NonZeroUsize},
    path::Path,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    site: String,
    collector: String,
    channel: Digest,
    unit: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    id: Name,
    relation: Name,
    supply: Input,
    demand: Input,
    hold_ms: NonZeroU32,
    delay_ms: NonZeroU64,
    max_observations: NonZeroUsize,
    ticket: Ticket,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ticket {
    action: Name,
    target: Name,
    entity: Name,
    policy: Digest,
    valid_for_ms: NonZeroU32,
}

impl Rule {
    fn ticket_request(
        &self,
        episode: Episode,
        at: TimestampMs,
        left: ChainHead,
        right: ChainHead,
    ) -> anyhow::Result<ActionRequest> {
        let expires = at
            .get()
            .checked_add(i64::from(self.ticket.valid_for_ms.get()))
            .context("ticket expiry overflow")?;
        let incident = episode.incident_key();
        let parameters = json!({
            "relation":self.relation, "supply":position(&self.supply,Some(left)),
            "demand":position(&self.demand,Some(right)),
        });
        let request = ActionRequest {
            action_id: action_id(&incident, self.ticket.action.as_str(), 0),
            site: episode.binding.site,
            incident_key: incident,
            action: self.ticket.action.as_str().into(),
            step: 0,
            of_action: None,
            principal: format!("rule {}", self.id.as_str()),
            policy: self.ticket.policy.0,
            target_scope: self.supply.site.clone(),
            target_instance: self.ticket.target.as_str().into(),
            target_entity_kind: self.ticket.entity.as_str().into(),
            target_external_id: None,
            expected_revision: None,
            operation: "create_ticket".into(),
            parameters: Bytes(serde_json::to_vec(&parameters)?),
            valid_until_event: expires,
            valid_until_wall: expires,
        };
        RulesRecord::ActionRequest(request.clone()).validate()?;
        Ok(request)
    }
}

async fn capture(
    context: &Context,
    directory: &Path,
    input: &Input,
    limit: NonZeroUsize,
    range: std::ops::Range<TimestampMs>,
) -> anyhow::Result<(Endpoint, Option<SiteFrontier>, Vec<Observation>)> {
    let endpoint = Endpoint {
        site: EdgeId::new(&input.site)?,
        log: LogId::raw(EdgeId::new(&input.collector)?),
    };
    let dir = directory
        .join("copies")
        .join(endpoint.log.edge.as_str())
        .join(endpoint.log.kind.as_str());
    if !dir.try_exists()? {
        return Ok((endpoint, None, Vec::new()));
    }
    let policy = super::replica::policy(&context.config)?;
    let page = policy.storage.batch_records;
    let reader = super::replica::open_evidence(&dir, policy, true, &context.owners)?;
    let Some(head) = reader.acked_head()? else {
        return Ok((endpoint, None, Vec::new()));
    };
    let rows = cross_site::observations(
        &endpoint,
        ChannelId::from_hash(input.channel.0),
        &reader,
        head,
        page,
        limit,
        range,
    )
    .await?;
    let frontier = rows.last().map(|row| SiteFrontier {
        site: endpoint.site.clone(),
        log: endpoint.log.clone(),
        position: head,
        through: row.at,
    });
    Ok((endpoint, frontier, rows))
}

fn position(input: &Input, head: Option<ChainHead>) -> serde_json::Value {
    head.map(|h| json!({"site":input.site,"collector":input.collector,"log":"raw","sequence":h.id().get(),"hash":h.hash().to_string()})).unwrap_or_default()
}

pub(super) fn run(
    context: &Context,
    path: &Path,
    directory: &Path,
    from_ms: i64,
    to_ms: i64,
) -> anyhow::Result<()> {
    let bytes = kyubi_fs::read_bounded(
        path,
        kyubi_collector::settings::bootstrap()
            .runtime
            .runtime_input_max_bytes,
    )?;
    let rule: Rule = toml::from_str(std::str::from_utf8(&bytes)?)?;
    ensure!(from_ms < to_ms, "invalid rehearsal interval");
    ensure!(
        rule.supply.site != rule.demand.site,
        "cross-site inputs must name different sites"
    );
    ensure!(
        !rule.supply.unit.trim().is_empty() && rule.supply.unit == rule.demand.unit,
        "input units must match"
    );
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
        let range = TimestampMs::new(from_ms)..TimestampMs::new(to_ms);
        let (a, ah, supply) = capture(context, directory, &rule.supply, rule.max_observations, range.clone()).await?;
        let (b, bh, demand) = capture(context, directory, &rule.demand, rule.max_observations, range.clone()).await?;
        let end = TimestampMs::new(to_ms);
        let coverage = cross_site::window(&a, &b, ah.as_ref(), bh.as_ref(), end);
        println!("{}", json!({"rule":rule.id,"relation":rule.relation,"replay":true,
            "supply_head":position(&rule.supply,ah.as_ref().map(|f|f.position)),
            "demand_head":position(&rule.demand,bh.as_ref().map(|f|f.position))}));
        if let cross_site::Window::Incomplete {from_missing, to_missing} = coverage {
            let missing: Vec<_> = [
                from_missing.then_some(&rule.supply.site),
                to_missing.then_some(&rule.demand.site),
            ].into_iter().flatten().collect();
            println!("{}", json!({"result":"incomplete", "sites":missing}));
            return Ok(());
        }
        rule.evaluate(&supply, &demand, range, &coverage, |decision| {
            let ticket = decision.request.as_ref().map(|request| json!({
                "site":request.target_scope, "incident":request.incident_key.to_string(),
                "action_id":request.action_id.to_string(),"target":request.target_instance,
                "entity":request.target_entity_kind,"expires_ms":request.valid_until_wall
            }));
            let (label, since) = match decision.outcome {
                Expectation::Confirmed => ("confirmed", None),
                Expectation::Deficit(t) => ("deficit", Some(t.get())),
                Expectation::TicketDue(t) => ("ticket_due", Some(t.get())),
                Expectation::Unknown => ("unknown", None),
                Expectation::Waiting => ("incomplete", None),
                Expectation::AlreadyEvaluated => return Ok(()),
            };
            println!("{}",json!({"at_ms":decision.at.get(),"result":label,"since_ms":since,"ticket":ticket,
                "supply":position(&rule.supply,decision.supply),"demand":position(&rule.demand,decision.demand)}));
            Ok(())
        })
    })
}

struct Decision {
    at: TimestampMs,
    outcome: Expectation,
    supply: Option<ChainHead>,
    demand: Option<ChainHead>,
    request: Option<ActionRequest>,
}

impl Rule {
    fn evaluate(
        &self,
        supply: &[Observation],
        demand: &[Observation],
        range: std::ops::Range<TimestampMs>,
        coverage: &cross_site::Window<'_>,
        mut emit: impl FnMut(Decision) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let binding = BindingId {
            site: SiteId::new(&self.supply.site)?,
            rule: RuleId::new(self.id.as_str())?,
        };
        let instance =
            InstanceKey::Thing(serde_json::to_string(&(&self.relation, &self.demand.site))?);
        cross_site::replay_intervals(
            supply,
            demand,
            range,
            coverage,
            self.hold_ms,
            self.delay_ms,
            |at, outcome, supply, demand| {
                let request = if let Expectation::TicketDue(began) = outcome {
                    let episode = Episode {
                        binding: binding.clone(),
                        instance: instance.clone(),
                        window: WindowKey::Span(began.get(), began.get()),
                    };
                    Some(self.ticket_request(
                        episode,
                        at,
                        supply.context("missing supply proof")?,
                        demand.context("missing demand proof")?,
                    )?)
                } else {
                    None
                };
                emit(Decision {
                    at,
                    outcome,
                    supply,
                    demand,
                    request,
                })
            },
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_core::{Hash32, SeqId};

    #[test]
    fn reconnect_recreates_the_same_supplier_request_with_both_source_bookmarks() {
        let digest = "01".repeat(32);
        let document = format!(
            r#"
id = "below-demand"
relation = "supplies"
delay_ms = 86400000
hold_ms = 86400001
max_observations = 16
[ticket]
action = "open-ticket"
target = "maintenance"
entity = "work-order"
policy = "{digest}"
valid_for_ms = 10000
[supply]
site = "west"
collector = "box-west"
channel = "{digest}"
unit = "m3/h"
[demand]
site = "east"
collector = "box-east"
channel = "{digest}"
unit = "m3/h"
"#
        );
        let rule: Rule = toml::from_str(&document).unwrap();
        let frontier = |input: &Input, seal: u8| SiteFrontier {
            site: EdgeId::new(&input.site).unwrap(),
            log: LogId::raw(EdgeId::new(&input.collector).unwrap()),
            position: ChainHead::new(SeqId::FIRST, Hash32::from_bytes([seal; 32])),
            through: TimestampMs::new(86_400_001),
        };
        let left = frontier(&rule.supply, 1);
        let right = frontier(&rule.demand, 2);
        let row = |position, value| Observation {
            at: TimestampMs::new(0),
            position,
            value: Some(value),
        };
        let evaluate = |rule: &Rule| {
            let mut requests = Vec::new();
            rule.evaluate(
                &[row(left.position, 4.)],
                &[row(right.position, 7.)],
                TimestampMs::new(0)..right.through,
                &cross_site::Window::Complete {
                    from: &left,
                    to: &right,
                },
                |decision| {
                    requests.extend(decision.request);
                    Ok(())
                },
            )
            .unwrap();
            requests
        };
        let requests = evaluate(&rule);
        let [ticket] = requests.as_slice() else {
            panic!("expected one supplier request")
        };
        assert_eq!(ticket.target_scope, rule.supply.site);
        assert_eq!(ticket.valid_until_event, 86_410_000);
        let params: serde_json::Value = serde_json::from_slice(&ticket.parameters.0).unwrap();
        assert_eq!(
            params["supply"],
            position(&rule.supply, Some(left.position))
        );
        assert_eq!(
            params["demand"],
            position(&rule.demand, Some(right.position))
        );
        assert_eq!(requests, evaluate(&toml::from_str(&document).unwrap()));
        RulesRecord::ActionRequest(ticket.clone())
            .to_record()
            .unwrap();
    }
}
