//! Ontology is read once at compilation, never while translating messages.
use crate::{
    Error, Limits, digest,
    profile::{Language, Model, Wire},
};
use kyubi_context_contract::context::{ContextResolver, PointMeaning};
use kyubi_core::{ChannelId, Hash32, SourceChannel};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    num::NonZeroUsize,
    sync::Arc,
};
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
/// One company spelling over a confirmed kind and measure.
pub struct Rule {
    /// Confirmed ontology kind selected by this rule.
    pub kind: String,
    /// Confirmed measure selected by this rule.
    pub measure: String,
    /// Wire path or company template.
    pub path: String,
    /// Declared key spelling or selector.
    pub key: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
/// Company UNS rules, entirely supplied as data.
pub struct Pack {
    /// Explicit company publication rules; empty keeps resolver paths.
    pub rules: Vec<Rule>,
}
impl Pack {
    /// Validate a company path pack independently of any channel mapping.
    /// # Errors
    /// Oversized, malformed or conflicting rules/templates.
    pub fn load(bytes: &[u8], limits: &Limits) -> Result<Self, Error> {
        limits.validate()?;
        if bytes.len() > limits.document_bytes {
            return Err(Error::Budget("pack bytes"));
        }
        let raw: &serde_json::value::RawValue = serde_json::from_slice(bytes)?;
        crate::validation::bounded(raw, limits.depth, limits.fields)?;
        let pack: Self = serde_json::from_slice(bytes)?;
        pack.validate(limits)?;
        Ok(pack)
    }
    fn validate(&self, limits: &Limits) -> Result<(), Error> {
        if self.rules.len() > limits.fields {
            return Err(Error::Budget("pack rules"));
        }
        let mut seen = BTreeSet::new();
        for rule in &self.rules {
            if !seen.insert((&rule.kind, &rule.measure)) {
                return Err(Error::Collision("kind and measure".into()));
            }
            for text in [&rule.kind, &rule.measure, &rule.path, &rule.key] {
                if text.is_empty()
                    || text.len() > limits.text_bytes
                    || text.chars().any(char::is_control)
                {
                    return Err(Error::Document("invalid pack text"));
                }
            }
            for template in [&rule.path, &rule.key] {
                let mut rest = template.as_str();
                let mut slots = 0;
                while let Some((literal, tail)) = rest.split_once('{') {
                    let (key, next) = tail
                        .split_once('}')
                        .ok_or(Error::Document("unclosed template"))?;
                    if literal.contains('}') || key.is_empty() || key.contains(['{', '/']) {
                        return Err(Error::Document("invalid template slot"));
                    }
                    slots += 1;
                    if slots > limits.fields {
                        return Err(Error::Budget("template slots"));
                    }
                    rest = next;
                }
                if rest.contains('}') {
                    return Err(Error::Document("unmatched template delimiter"));
                }
            }
        }
        Ok(())
    }
}
/// Already-reviewed mapping cells; the existing resolver decides their meaning.
#[derive(Clone, Debug)]
pub struct Binding {
    /// Exact payload key supplied by the confirmed binding.
    pub key: String,
    /// Exact incoming path used by the lookup table.
    pub wire_key: String,
    /// Identifier of the captured language implementation.
    pub profile: String,
    /// Existing stable channel identity.
    pub channel: SourceChannel,
    /// Declared payload selectors or confirmed mapping cells.
    pub fields: BTreeMap<String, String>,
    /// Cells confirmed by the mapping review.
    pub confirmed: BTreeSet<String>,
}
#[derive(Clone, Debug)]
/// An explicitly unfilled publication slot.
pub struct Gap {
    /// Existing stable channel identity.
    pub channel: ChannelId,
    /// Plain reason this channel cannot fill an outward template.
    pub cause: String,
}
#[derive(Clone, Debug)]
/// Precompiled routing and encoding decision.
pub struct Entry {
    /// Existing stable channel identity.
    pub channel: SourceChannel,
    /// Immutable compiled language implementation.
    pub language: Arc<dyn Language>,
    /// Wire path or company template.
    pub path: String,
    /// Declared key spelling or selector.
    pub key: String,
    /// Confirmed kind and measure from the injected resolver.
    pub meaning: PointMeaning,
}
#[derive(Debug)]
/// Immutable ingress, egress and reverse lookup indices.
pub struct Table {
    digest: Hash32,
    ingress: HashMap<String, Entry>,
    egress: HashMap<ChannelId, Entry>,
    inward: HashMap<String, Entry>,
    /// Required output slots that confirmed data could not fill.
    pub(crate) gaps: Vec<Gap>,
    /// Captured deployment resource policy.
    pub(crate) limits: Limits,
}
impl Table {
    /// Captured immutable resource policy.
    pub fn limits(&self) -> &Limits {
        &self.limits
    }
    /// Required slots that could not be filled from confirmed mapping cells.
    pub fn gaps(&self) -> &[Gap] {
        &self.gaps
    }
    /// Decode an existing company path using its reverse compiled entry.
    /// # Errors
    /// Path or key is not mapped, or the payload is malformed.
    pub fn decode_inward(&self, wire: &Wire) -> Result<(SourceChannel, Model), Error> {
        let entry = self
            .inward
            .get(&wire.path)
            .ok_or(Error::Wire("company path is not mapped"))?;
        let model = entry.language.decode(&Wire {
            path: String::new(),
            bytes: wire.bytes.clone(),
        })?;
        if model.key != entry.key {
            return Err(Error::Wire("company payload key does not match path"));
        }
        Ok((entry.channel.clone(), model))
    }

    /// Compile immutable indices from reviewed inputs; any collision refuses the whole candidate.
    /// `captured_revision` identifies the reviewed mapping and schema-pack bundle together.
    /// # Errors
    /// Budgets, profile references, schema resolution or collision validation fail.
    pub fn compile(
        profiles: &BTreeMap<String, Arc<dyn Language>>,
        pack: &Pack,
        bindings: &[Binding],
        resolver: &dyn ContextResolver,
        captured_revision: Hash32,
        limits: Limits,
    ) -> Result<Self, Error> {
        limits.validate()?;
        pack.validate(&limits)?;
        if profiles.len() > limits.fields || bindings.len() > limits.channels {
            return Err(Error::Budget("table inputs"));
        }
        let mut ingress = HashMap::with_capacity(bindings.len());
        let mut egress = HashMap::with_capacity(bindings.len());
        let mut inward = HashMap::with_capacity(bindings.len());
        let mut gaps = Vec::new();
        let mut canonical = Vec::new();
        let bound = NonZeroUsize::new(limits.text_bytes).ok_or(Error::Budget("text bytes"))?;
        for b in bindings {
            b.channel.validate()?;
            if b.key.is_empty()
                || b.key.len() > limits.text_bytes
                || b.fields.len() > limits.fields
                || b.confirmed.len() > limits.fields
                || b.fields
                    .iter()
                    .any(|(k, v)| k.len() > limits.text_bytes || v.len() > limits.text_bytes)
                || b.wire_key.is_empty()
                || b.wire_key.len() > limits.text_bytes
            {
                return Err(Error::Budget("mapping cells"));
            }
            let language = profiles
                .get(&b.profile)
                .ok_or(Error::Document("unknown profile"))?
                .clone();
            let fields = b
                .fields
                .iter()
                .filter(|(k, _)| b.confirmed.contains(*k))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect::<BTreeMap<_, _>>();
            let context = resolver.resolve(&fields, b.channel.address.as_str());
            let meaning = resolver.point(&fields, &b.confirmed);
            let rule = pack.rules.iter().find(|r| {
                Some(&r.kind) == meaning.kind.value() && Some(&r.measure) == meaning.measure.value()
            });
            let rendered = if let Err(error) = &context {
                Err(error.clone())
            } else if pack.rules.is_empty() {
                context
                    .as_ref()
                    .map(|c| (c.topic.clone(), b.key.clone()))
                    .map_err(Clone::clone)
            } else if let Some(rule) = rule {
                kyubi_context::schema_pack::render_template(&rule.path, &fields, bound).and_then(
                    |p| {
                        Ok((
                            p,
                            kyubi_context::schema_pack::render_template(&rule.key, &fields, bound)?,
                        ))
                    },
                )
            } else {
                Err(kyubi_context_contract::context::ContextError {
                    field: String::new(),
                    reason: "no company rule for confirmed kind and measure".into(),
                })
            };
            let mut entry = Entry {
                channel: b.channel.clone(),
                language,
                path: String::new(),
                key: String::new(),
                meaning,
            };
            let rendered_evidence = match rendered {
                Ok((path, key)) => {
                    if path.is_empty() || key.is_empty() {
                        return Err(Error::Document("empty rendered route"));
                    }
                    entry.path = path;
                    entry.key = key;
                    if inward.insert(entry.path.clone(), entry.clone()).is_some() {
                        return Err(Error::Collision(entry.path.clone()));
                    }
                    if egress.insert(b.channel.id(), entry.clone()).is_some() {
                        return Err(Error::Collision(b.channel.id().to_string()));
                    }
                    serde_json::json!([entry.path, entry.key])
                }
                Err(e) => {
                    gaps.push(Gap {
                        channel: b.channel.id(),
                        cause: e.to_string(),
                    });
                    serde_json::json!({"gap":e.to_string()})
                }
            };
            if ingress.insert(b.wire_key.clone(), entry.clone()).is_some() {
                return Err(Error::Collision(b.wire_key.clone()));
            }
            canonical.push(serde_json::json!([
                b.wire_key,
                b.key,
                b.profile,
                b.channel.device.as_str(),
                b.channel.adapter,
                b.channel.address.as_str(),
                b.channel.encoding.code(),
                b.fields,
                b.confirmed,
                context.as_ref().ok(),
                [
                    entry.meaning.kind.value(),
                    entry.meaning.measure.value(),
                    entry.meaning.sort.value()
                ],
                rendered_evidence
            ]));
        }
        canonical.sort_by_cached_key(serde_json::Value::to_string);
        let profile_digests = profiles
            .iter()
            .map(|(k, v)| (k, v.digest().to_string()))
            .collect::<BTreeMap<_, _>>();
        let digest = digest(&serde_json::to_vec(&(
            captured_revision.to_string(),
            profile_digests,
            pack,
            canonical,
            &limits,
        ))?);
        Ok(Self {
            digest,
            ingress,
            egress,
            inward,
            gaps,
            limits,
        })
    }
    /// Captured content digest.
    pub fn digest(&self) -> Hash32 {
        self.digest
    }
    /// Look up one exact incoming path.
    pub fn ingress(&self, key: &str) -> Option<&Entry> {
        self.ingress.get(key)
    }
    /// Resolve an existing company path back to its confirmed meaning.
    pub fn inward(&self, path: &str) -> Option<&Entry> {
        self.inward.get(path)
    }
    /// Number of compiled incoming channels.
    pub fn channels(&self) -> usize {
        self.ingress.len()
    }
    /// Encode using only the precompiled channel entry.
    /// # Errors
    /// Channel is unmapped or the language cannot encode the model.
    pub fn encode(&self, channel: ChannelId, model: &Model) -> Result<Wire, Error> {
        let e = self
            .egress
            .get(&channel)
            .ok_or(Error::Wire("channel has a mapping gap"))?;
        let mut value = model.clone();
        value.key.clone_from(&e.key);
        let mut wire = e.language.encode(&value)?;
        wire.path.clone_from(&e.path);
        Ok(wire)
    }
}
