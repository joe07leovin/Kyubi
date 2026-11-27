//! The engine's plans from the rule book: each running, not paused version with a binding to
//! this site, checked by the engine. A version that does not check is not run, and the reason
//! is kept for the Rules screen; the others still run.

use kyubi_rules_contract::rules::SiteId;
use kyubi_rules_engine::plan::{Plan, Policy};
use kyubi_rules_lang::pack::Pack;
use std::collections::BTreeMap;

/// This site's id for the engine: the edge id in the engine's site spelling (lower case
/// letters, digits and inner hyphens, at most 32), or None when it cannot be spelled so.
pub(crate) fn site(edge: &str) -> Option<SiteId> {
    let spelled: String = edge
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let spelled = spelled.trim_matches('-');
    if spelled.is_empty() || spelled.len() > 32 || spelled.contains("--") {
        return None;
    }
    SiteId::new(spelled).ok()
}

/// The generated binding of `rule` (its id and version) to `site`. It binds one value, the
/// site (`binding.site`): the strict document reader keeps no empty map.
pub(crate) fn binding(rule: &str, version: u64, site: &SiteId) -> String {
    let site = site.as_str();
    format!(
        "schema: kyubi.binding/v1\nrule: {rule}\nsite: {site}\nversion: {version}\nbinding: {{site: {site}}}\n"
    )
}

/// What runs, and what does not with its reason.
#[derive(Debug, Default)]
pub(crate) struct Plans {
    pub(crate) running: Vec<Plan>,
    pub(crate) refused: BTreeMap<String, String>,
}

/// Check each `(id, canonical rule)` for `site`.
pub(crate) fn check(
    rules: &[(String, Vec<u8>)],
    site: &SiteId,
    pack: &Pack,
    policy: &Policy,
) -> Plans {
    let mut plans = Plans::default();
    for (id, canonical) in rules {
        let checked = std::str::from_utf8(canonical)
            .map_err(|_| "the rule is not text".to_owned())
            .and_then(|text| {
                let limits = kyubi_rules_lang::document::Limits {
                    bytes: policy.document_bytes,
                    depth: policy.expression_depth,
                };
                let document = kyubi_rules_lang::document::Document::parse(
                    kyubi_rules_lang::document::Kind::Rule,
                    text,
                    limits,
                    pack,
                )
                .map_err(|e| e.to_string())?;
                // Cross-site plans are evaluated over the central verified copies.
                if document.value().get("cross_site").is_some() {
                    return Ok(None);
                }
                let version = document.value()["version"]
                    .as_u64()
                    .ok_or_else(|| "the rule has no version".to_owned())?;
                Plan::check(
                    text,
                    &binding(id, version, site),
                    pack,
                    policy,
                    kyubi_rules_engine::plan::thing_names(),
                )
                .map(Some)
                .map_err(|e| e.to_string())
            });
        match checked {
            Ok(Some(plan)) => plans.running.push(plan),
            Ok(None) => {}
            Err(reason) => {
                plans.refused.insert(id.clone(), reason);
            }
        }
    }
    plans
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = "schema: kyubi.rule/v1\nid: hot-tank\nversion: 1\nabout: Hot tank\nowner: role:operator\nscope:\n  for_each:\n    kind: tank\ninputs:\n  temp:\n    of: this\n    measure: temperature\n    unit: Cel\n    quality: good\n    hold_up_to: 10s\nwhen:\n- on_change:\n  - temp\nresult:\n  name: high temperature\n  kind: flag\n  condition: held(temp > 75, 5m)\ntests: rules/hot-tank.test.yaml\n";

    fn policy() -> Policy {
        crate::runtime::Settings::shipped().policy
    }

    #[test]
    fn the_edge_id_is_spelled_as_a_site_or_refused() {
        assert_eq!(
            site("Edge_Test").map(|s| s.as_str().to_owned()),
            Some("edge-test".into())
        );
        for bad in ["", "--", "a--b", &"x".repeat(33)] {
            assert!(site(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn approved_cross_site_shape_round_trips_without_creating_a_plant_plan() {
        use kyubi_rules_lang::document::{Document, Kind, Limits};
        let rule = include_str!("../../tests/fixtures/cross-site-rule.yaml");
        let policy = policy();
        let limits = Limits {
            bytes: policy.document_bytes,
            depth: policy.expression_depth,
        };
        let pack = crate::book::tests_pack();
        let doc = Document::parse(Kind::Rule, rule, limits, &pack).unwrap();
        let canonical = doc.canonical_yaml().unwrap();
        assert_eq!(
            doc.value(),
            Document::parse(
                Kind::Rule,
                std::str::from_utf8(&canonical).unwrap(),
                limits,
                &pack
            )
            .unwrap()
            .value()
        );
        let plans = check(
            &[("delivery-deficit".into(), canonical)],
            &site("west").unwrap(),
            &pack,
            &policy,
        );
        assert!(plans.refused.is_empty(), "{:?}", plans.refused);
        assert!(plans.running.is_empty());
        assert!(
            Document::parse(
                Kind::Rule,
                &rule.replace("site: east", "site: west"),
                limits,
                &pack
            )
            .is_err()
        );
    }

    #[test]
    fn a_rule_that_does_not_check_is_refused_with_its_reason_and_the_others_run() {
        let site = site("edge-test").unwrap();
        let broken = RULE
            .replace("hot-tank", "broken")
            .replace("temp > 75", "nothing > 75");
        let plans = check(
            &[
                ("hot-tank".into(), RULE.into()),
                ("broken".into(), broken.into()),
            ],
            &site,
            &crate::book::tests_pack(),
            &policy(),
        );
        assert_eq!(plans.running.len(), 1, "{:?}", plans.refused);
        assert_eq!(plans.running[0].id().as_str(), "hot-tank");
        assert!(!plans.refused["broken"].is_empty());
    }
}
