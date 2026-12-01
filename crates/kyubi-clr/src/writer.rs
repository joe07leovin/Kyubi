//! One output's writer over the CLR output layer (hole 60): the write profile it encodes
//! through, its transport's addressing (bound to its settings once, when it opens), the record
//! reader of the log it delivers, and the contract it writes under. Every transport builds what
//! it sends only here: [`Writer::messages`], [`Writer::rows`] and [`Writer::metrics`] give the
//! three CLR forms, and [`Writer::answered`] is the one answer to which mapped fields a body,
//! row or metric list holds (from the profile's own fields, [`Compiled::emitted`]).
//!
//! A batch is encoded on a copy of the reader, so a retried batch reads exactly as it did the
//! first time; [`Writer::commit`] keeps the copy once the target confirmed it, and counts what
//! the confirmed forms were written without ([`crate::lost`]), which the package hands the host
//! with the confirmation ([`Writer::lost`]).
use std::collections::BTreeSet;

use kyubi_adapter_contract::adapter_sink::MappedLine;
use kyubi_adapter_contract::sample_reading::Sources;
use kyubi_core::{Envelope, LogId, SeqId};
use serde::Deserialize;

use crate::Error;
use crate::measures::{LabelKey, Measures};
use crate::output::{
    Addressing, Compiled, ContractRef, Disposition, DocumentLayout, EncodedMessage, Formats,
    MetricList, ModelSet, OutputRecord, ReadContext, Refused, Shape, TemplateOutcome,
    TemplatePoints, TypedRow, encode_documents, encode_label_row, encode_message, encode_metrics,
    encode_model, encode_row, encode_templates,
};

/// The shipped output-format settings (config/output-formats.toml), or the package's pinned
/// copy of them.
///
/// # Errors
/// The pinned copy does not read, or a limit is zero.
pub fn shipped_formats() -> Result<Formats, Error> {
    let settings = shipped_settings()?;
    let limit = std::num::NonZeroUsize::new(
        crate::output::OutputLimits::from_settings(&settings)?.max_profile_bytes,
    )
    .ok_or(Error::Budget("zero output-format limit"))?;
    Ok(Formats::without_languages(&settings)?
        .with_context_model(kyubi_context::schema_pack::Engine::empty(limit).pack.shape))
}

/// The output-format settings document: the shipped one, or the package's pinned copy.
fn shipped_settings() -> Result<String, Error> {
    kyubi_process::data::text(
        "output-formats.toml",
        include_str!("../../../config/output-formats.toml"),
    )
    .map_err(|_| Error::Document("output-format settings do not read"))
}

/// The bounds of [`shipped_formats`]: what a sealed profile record (kind 42) is held to.
///
/// # Errors
/// The settings do not read, or a limit is zero.
pub fn shipped_limits() -> Result<crate::output::OutputLimits, Error> {
    crate::output::OutputLimits::from_settings(&shipped_settings()?)
}

/// A format's name read as `id` and version (`id@version`).
fn named(format: &str) -> Result<(&str, u64), String> {
    format
        .rsplit_once('@')
        .and_then(|(id, v)| Some((id, v.parse::<u64>().ok()?)))
        .ok_or_else(|| format!("format `{format}` names no version"))
}

/// The shipped write profile `format` (`id@version`) as the record that seals it (kind 42): its
/// canonical form and digest, exactly as the output's own writer has them
/// ([`crate::output::Compiled::record`]), read with metric languages from `languages` (a metrics
/// profile writes from its language's quality table). What a contract pins and the log seals.
///
/// # Errors
/// The format names no version, is not shipped, does not read, or is shipped at another
/// version.
pub fn shipped_record(
    format: &str,
    languages: &std::path::Path,
) -> Result<crate::profile_record::FormatProfile, String> {
    let (id, _) = named(format)?;
    let shipped = shipped_profile(id)
        .ok_or_else(|| format!("format `{id}` is not shipped with this version"))?;
    let text = kyubi_process::data::text(&format!("{id}.toml"), shipped)?;
    let settings = shipped_settings().map_err(|e| e.to_string())?;
    let record = Formats::new(&settings, languages)
        .and_then(|formats| formats.canonical(text.as_bytes()))
        .map_err(|e| format!("format `{id}`: {e}"))?;
    if record.cite != format {
        return Err(format!(
            "format `{format}` is not here: this version has `{}`",
            record.cite
        ));
    }
    Ok(record)
}

include!(concat!(env!("OUT_DIR"), "/shipped_profiles.rs"));

/// The shipped write profile `id` (context/formats), embedded by the build.
#[must_use]
pub fn shipped_profile(id: &str) -> Option<&'static str> {
    SHIPPED_PROFILES
        .iter()
        .find(|(name, _)| *name == id)
        .map(|(_, text)| *text)
}

/// The form an output's transport sends: its package's own data (`formats.toml`). The formats it
/// takes are the shapes its versions declaration serves (`format@version`, the one list the
/// setup's `format` choice offers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accepted {
    /// The one form the transport sends.
    pub family: crate::output::Family,
}

/// A transport's addressing per written shape: its own data (`addressing.toml` of the package).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeAddressing {
    pub readings: Addressing,
    pub context: Addressing,
}

/// What a batch encodes to: each written record with its position, each record the profile
/// declares not sent (with why, for the screens), the first record the profile refuses (nothing
/// after it is encoded), and the reader as it stands after them. A record is never confirmed
/// with neither a message nor a declaration, but for a context set its transport sends per thing
/// ([`crate::output::Addressing::each`]) holding no thing of that type: one item per thing, so
/// none for none (nothing of it is any thing's).
#[derive(Debug)]
pub struct Batch<T> {
    /// The written records, in log order.
    pub items: Vec<(SeqId, T)>,
    /// The first record refused, with why: a loss the host records (set aside).
    pub refused: Option<(SeqId, String)>,
    /// Records the profile declares not sent: position, kind name and why.
    pub not_sent: Vec<NotSent>,
    reader: ReadContext,
    /// The labels this batch writes to the labels table, by meaning and language: held by the
    /// target once it confirms the batch.
    labelled: BTreeSet<LabelKey>,
}

impl<T> Batch<T> {
    /// The reader as it stands after this batch: what the next records read from.
    pub fn reader(&self) -> &ReadContext {
        &self.reader
    }
}

/// How a writer reads each record: its profile, contract, site name, selection and measures,
/// and the labels the target holds already.
struct ReadAs<'a> {
    profile: &'a Compiled,
    contract: &'a ContractRef,
    site_name: Option<&'a str>,
    admitted: Option<&'a BTreeSet<String>>,
    measures: Option<&'a Measures>,
    labelled: &'a BTreeSet<LabelKey>,
}

/// A record the profile declares not sent, as the screens show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotSent {
    /// Where it is in the log.
    pub at: SeqId,
    /// Its kind, by name.
    pub kind: String,
    /// Why the format does not send it (the profile's words).
    pub why: String,
}

/// One output's writer (see the module documentation).
#[derive(Debug, Clone)]
pub struct Writer {
    profile: Compiled,
    addressing: Option<ShapeAddressing>,
    samples: Sources,
    reader: Option<ReadContext>,
    contract: ContractRef,
    /// The site's signed name, read once when the writer opens.
    site_name: Option<String>,
    /// The things this output's selection admits; none: every thing a context set holds.
    admitted: Option<std::sync::Arc<BTreeSet<String>>>,
    /// Each channel's measure and the number each new label takes; none: no measure is written.
    measures: Option<std::sync::Arc<Measures>>,
    /// The labels confirmed batches wrote to the labels table since the measures were given.
    labelled: BTreeSet<LabelKey>,
    /// What the batches committed since the package last took it were written without.
    lost: crate::lost::LossTally,
    /// How the plant model is laid out as documents ([`Writer::documents`]); none: it is not.
    documents: Option<std::sync::Arc<DocumentLayout>>,
}

impl Writer {
    /// A writer of the profile `text`, loaded through `formats`.
    ///
    /// # Errors
    /// The profile does not load.
    pub fn load(formats: &Formats, text: &str) -> Result<Self, Error> {
        Ok(Self {
            profile: formats.load(text.as_bytes())?,
            addressing: None,
            samples: Sources::shipped(),
            reader: None,
            contract: ContractRef {
                name: String::new(),
                version: 0,
            },
            site_name: None,
            admitted: None,
            measures: None,
            labelled: BTreeSet::new(),
            lost: crate::lost::LossTally::default(),
            documents: None,
        })
    }

    /// The writer of `format` (`id@version`), one of the formats the output `serves` (none:
    /// the first), of the family its `formats.toml` names (`accepted`): the shipped profile, or
    /// the package's pinned copy of it (`<id>.toml`), loaded through the shipped settings. The
    /// version is the profile's own: a format the output does not have at that version is
    /// refused, never another version written in its place.
    ///
    /// # Errors
    /// The format is not served, not shipped at that version, does not load or writes another
    /// family.
    pub fn selected(
        format: Option<&str>,
        accepted: &str,
        serves: &[String],
    ) -> Result<Self, String> {
        Self::selected_with(
            format,
            accepted,
            serves,
            &shipped_formats().map_err(|e| e.to_string())?,
        )
    }

    /// [`Writer::selected`], its profile loaded through `formats`: the output's composition root
    /// injects what its family needs (a metrics output its codec's datatypes and its language).
    ///
    /// # Errors
    /// As [`Writer::selected`].
    pub fn selected_with(
        format: Option<&str>,
        accepted: &str,
        serves: &[String],
        formats: &Formats,
    ) -> Result<Self, String> {
        let accepted: Accepted =
            toml::from_str(accepted).map_err(|e| format!("the output's formats: {e}"))?;
        let format = match format {
            Some(f) => f,
            None => serves
                .first()
                .ok_or("this output serves no format")?
                .as_str(),
        };
        if !serves.iter().any(|f| f == format) {
            return Err(format!(
                "this output does not write format `{format}`; it writes {}",
                serves.join(", ")
            ));
        }
        let writer = Self::shipped_with(format, formats)?;
        let profile = writer.profile.profile();
        if profile.family != accepted.family {
            return Err(format!(
                "format `{format}` writes {:?}, this output sends {:?}",
                profile.family, accepted.family
            ));
        }
        Ok(writer)
    }

    /// The writer of the shipped format `format` (`id@version`), at exactly that version: the
    /// one place a format named by data becomes its writer.
    ///
    /// # Errors
    /// The format names no version, is not shipped, does not load or is shipped at another
    /// version.
    pub fn shipped(format: &str) -> Result<Self, String> {
        Self::shipped_with(format, &shipped_formats().map_err(|e| e.to_string())?)
    }

    /// [`Writer::shipped`], loaded through `formats`.
    ///
    /// # Errors
    /// As [`Writer::shipped`].
    pub fn shipped_with(format: &str, formats: &Formats) -> Result<Self, String> {
        let (id, version) = named(format)?;
        let shipped = shipped_profile(id)
            .ok_or_else(|| format!("format `{id}` is not shipped with this output"))?;
        let text = kyubi_process::data::text(&format!("{id}.toml"), shipped)?;
        let writer = Self::load(formats, &text).map_err(|e| format!("format `{id}`: {e}"))?;
        let profile = writer.profile.profile();
        if profile.version != version {
            return Err(format!(
                "format `{format}` is not here: this output has `{}`",
                writer.profile.cite()
            ));
        }
        Ok(writer)
    }

    /// The same writer addressing messages by `text` (a [`ShapeAddressing`] document), each
    /// setting part bound to its value from `settings` now.
    ///
    /// # Errors
    /// The addressing does not read, a setting has no value, or its escape rule refuses it.
    pub fn addressed(
        mut self,
        text: &str,
        settings: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, String> {
        let data: ShapeAddressing =
            toml::from_str(text).map_err(|e| format!("the output's addressing: {e}"))?;
        let bind = |a: &Addressing| a.bind(&settings).map_err(|e| e.to_string());
        self.addressing = Some(ShapeAddressing {
            readings: bind(&data.readings)?,
            context: bind(&data.context)?,
        });
        Ok(self)
    }

    /// The same writer writing of each context set only the things `ids` names and what they
    /// refer to: an output whose selection admits only some points never publishes the others'
    /// context.
    #[must_use]
    pub fn admitting(mut self, ids: BTreeSet<String>) -> Self {
        self.admitted = Some(std::sync::Arc::new(ids));
        self
    }

    /// The same writer writing each reading's measure (its number, label and the label's
    /// source, where the profile's fields say so) from `measures`, one lookup by the reading's
    /// point id, and, for a profile with a labels table, each label the target does not hold yet
    /// once, beside the first reading of it, under the number `measures` gives it. The labels
    /// written so far are forgotten: `measures` says what the target holds now.
    #[must_use]
    pub fn measuring(mut self, measures: Measures) -> Self {
        self.measures = Some(std::sync::Arc::new(measures));
        self.labelled.clear();
        self
    }

    /// The same writer laying the plant model out as documents by `layout` (the output's
    /// publication layout, [`Writer::documents`]).
    ///
    /// # Errors
    /// The layout does not hold ([`DocumentLayout::validate`]).
    pub fn laid_out(mut self, layout: DocumentLayout) -> Result<Self, String> {
        layout.validate()?;
        self.documents = Some(std::sync::Arc::new(layout));
        Ok(self)
    }

    pub fn profile(&self) -> &Compiled {
        &self.profile
    }

    /// Start reading `log` from its first delivered record: no context in force yet.
    pub fn open(&mut self, log: LogId) {
        self.reader = Some(ReadContext::new(log, self.samples.clone()));
        self.site_name = kyubi_adapter_contract::adapter_sink::site_name();
    }

    /// The contract the next records are written under, as the host cites it
    /// (`output@version`); none or one that does not read writes version 0 under no name.
    pub fn contract(&mut self, cited: Option<&str>) {
        self.contract = cited
            .and_then(|c| c.rsplit_once('@'))
            .and_then(|(name, version)| {
                Some(ContractRef {
                    name: name.to_owned(),
                    version: version.parse().ok()?,
                })
            })
            .unwrap_or(ContractRef {
                name: String::new(),
                version: 0,
            });
    }

    /// The mapped lines among `lines` whose field the profile writes for a reading: the one
    /// answer to what a body, row or metric list holds. A field the profile does not write is
    /// never answered, and of two lines for one field only the first.
    pub fn answered<'a>(
        &self,
        lines: impl IntoIterator<Item = &'a MappedLine>,
    ) -> Vec<&'a MappedLine> {
        let emitted: BTreeSet<&str> = self.profile.emitted(Shape::Reading).collect();
        let mut seen = BTreeSet::new();
        lines
            .into_iter()
            .filter(|l| emitted.contains(l.field.as_str()) && seen.insert(l.field.as_str()))
            .collect()
    }

    /// Resume reading mid-log: `in_force` is the record in force before the next record (the
    /// host reads it from the sealed log, [`ReadContext::resumed`]), so readings after a
    /// restart resolve against the context they would have in one pass. Not open: nothing.
    pub fn resume(&mut self, in_force: &Envelope) {
        if let Some(reader) = &self.reader {
            self.reader = Some(
                ReadContext::new(reader.log().clone(), self.samples.clone()).resumed(in_force),
            );
        }
    }

    /// The reader the next batch reads from; none before [`Writer::open`].
    pub fn reader(&self) -> Option<&ReadContext> {
        self.reader.as_ref()
    }

    /// Keep the reader of a batch the target confirmed, and count what its forms were
    /// written without.
    pub fn commit<T: crate::lost::Written>(&mut self, batch: &Batch<T>) {
        self.reader = Some(batch.reader.clone());
        self.labelled.extend(batch.labelled.iter().cloned());
        self.lost
            .count(batch.items.iter().map(|(at, item)| (*at, item)));
    }

    /// [`Writer::commit`] for a batch of rows and the plant-model rows of the same records: one
    /// count, so what both were written without is counted once per record.
    pub fn commit_with_model(&mut self, rows: &Batch<TypedRow>, model: &Batch<ModelSet>) {
        self.reader = Some(rows.reader.clone());
        self.labelled.extend(rows.labelled.iter().cloned());
        let mut forms: Vec<(SeqId, &dyn crate::lost::Written)> = rows
            .items
            .iter()
            .map(|(at, item)| (*at, item as &dyn crate::lost::Written))
            .chain(
                model
                    .items
                    .iter()
                    .map(|(at, item)| (*at, item as &dyn crate::lost::Written)),
            )
            .collect();
        forms.sort_by_key(|(at, _)| *at);
        self.lost.count(forms);
    }

    /// What the batches committed since the last call were written without: the package
    /// takes it once per delivery and hands it to the host with the confirmation.
    pub fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        self.lost.take()
    }

    /// `envelopes` as messages, addressed by the transport's addressing per shape.
    ///
    /// # Errors
    /// The writer is not open or has no addressing.
    pub fn messages(&self, envelopes: &[Envelope]) -> Result<Batch<EncodedMessage>, Error> {
        let reader = self
            .reader
            .clone()
            .ok_or(Error::Document("the writer is not open"))?;
        self.messages_from(reader, envelopes)
    }

    /// `envelopes` as messages read from `reader`: one a batch of this writer left
    /// ([`Batch::reader`]), kept by an output that writes an earlier record again (a republish
    /// after a lost session) so it reads exactly as it did the first time. The writer's own
    /// reader is left as it is.
    ///
    /// # Errors
    /// The writer has no addressing, or `reader` reads another log.
    pub fn messages_from(
        &self,
        reader: ReadContext,
        envelopes: &[Envelope],
    ) -> Result<Batch<EncodedMessage>, Error> {
        let addressing = self
            .addressing
            .as_ref()
            .ok_or(Error::Document("a message output names its addressing"))?;
        if self
            .reader
            .as_ref()
            .is_some_and(|r| r.log() != reader.log())
        {
            return Err(Error::Document("the reader reads another log"));
        }
        Self::each_from(&self.read_as(), reader, envelopes, |record| {
            match (record.shape(), &addressing.context.each) {
                // One message per thing the set holds, when the transport keeps one per thing.
                (Some(Shape::Context), Some(entity)) => record
                    .each(entity)
                    .iter()
                    .map(|thing| encode_message(thing, &self.profile, &addressing.context))
                    .collect(),
                (Some(Shape::Context), None) => {
                    encode_message(record, &self.profile, &addressing.context).map(|m| vec![m])
                }
                _ => encode_message(record, &self.profile, &addressing.readings).map(|m| vec![m]),
            }
        })
    }

    /// `envelopes` as message bodies with no address: what a screen shows of a message before
    /// any output is chosen (a set-up preview). Never sent: an output sends only
    /// [`Writer::messages`], addressed by its transport.
    ///
    /// # Errors
    /// The writer is not open.
    pub fn bodies(&self, envelopes: &[Envelope]) -> Result<Batch<EncodedMessage>, Error> {
        let unaddressed = Addressing {
            key: None,
            topic: Vec::new(),
            parts: None,
            each: None,
            escape: crate::output::Escape::new(crate::output::EscapeData {
                keep: String::new(),
                other: crate::output::Outside::Refuse,
                refuse: Vec::new(),
                max_bytes: None,
                refuse_chars: String::new(),
            })
            .map_err(|_| Error::Document("the empty escape rule"))?,
        };
        self.each(envelopes, |record| {
            encode_message(record, &self.profile, &unaddressed).map(|m| vec![m])
        })
    }

    /// The context sets among `envelopes` as one document per thing of the layout's root type
    /// ([`crate::output::encode_documents`]), addressed by the transport's context addressing:
    /// the plant model's rows of the profile laid out as [`Writer::laid_out`] says. Records that
    /// hold no context set have none.
    ///
    /// # Errors
    /// The writer is not open, or has no addressing or no layout.
    pub fn documents(&self, envelopes: &[Envelope]) -> Result<Batch<EncodedMessage>, Error> {
        let addressing = self
            .addressing
            .as_ref()
            .ok_or(Error::Document("a document output names its addressing"))?;
        let layout = self
            .documents
            .as_deref()
            .ok_or(Error::Document("a document output names its layout"))?;
        self.each(envelopes, |record| match record.shape() {
            Some(Shape::Context) => {
                encode_documents(record, &self.profile, layout, &addressing.context)
            }
            _ => Ok(Vec::new()),
        })
    }

    /// `envelopes` as typed rows: each record's row, and beside the first reading of a measure's
    /// label the target does not hold yet, that label's row.
    ///
    /// # Errors
    /// The writer is not open.
    pub fn rows(&self, envelopes: &[Envelope]) -> Result<Batch<TypedRow>, Error> {
        self.each(envelopes, |record| {
            let mut rows = vec![encode_row(record, &self.profile)?];
            rows.extend(encode_label_row(record, &self.profile)?);
            Ok(rows)
        })
    }

    /// The plant-model rows of the context sets among `envelopes` (under the profile's
    /// `model_field`s): the rows an output that keeps the plant model in tables writes beside
    /// each context set's own row. Records that hold no context set have none.
    ///
    /// # Errors
    /// The writer is not open.
    pub fn model(&self, envelopes: &[Envelope]) -> Result<Batch<ModelSet>, Error> {
        self.each(envelopes, |record| {
            Ok(encode_model(record, &self.profile)?.into_iter().collect())
        })
    }

    /// Whether the format writes plant-model rows at all.
    #[must_use]
    pub fn writes_model(&self) -> bool {
        !self.profile.profile().model_fields.is_empty()
    }

    /// `envelopes` as Sparkplug metric lists.
    ///
    /// # Errors
    /// The writer is not open.
    pub fn metrics(&self, envelopes: &[Envelope]) -> Result<Batch<MetricList>, Error> {
        self.each(envelopes, |record| {
            encode_metrics(record, &self.profile).map(|m| vec![m])
        })
    }

    /// `envelopes` as metric lists read from `reader` (one a batch of this writer left): an
    /// output that writes an earlier record again (a replay after a lost session) reads it
    /// exactly as it did the first time. The writer's own reader is left as it is.
    ///
    /// # Errors
    /// `reader` reads another log.
    pub fn metrics_from(
        &self,
        reader: ReadContext,
        envelopes: &[Envelope],
    ) -> Result<Batch<MetricList>, Error> {
        if self
            .reader
            .as_ref()
            .is_some_and(|r| r.log() != reader.log())
        {
            return Err(Error::Document("the reader reads another log"));
        }
        Self::each_from(&self.read_as(), reader, envelopes, |record| {
            encode_metrics(record, &self.profile).map(|m| vec![m])
        })
    }

    /// The template model of each context set among `envelopes` (under the profile's
    /// `[templates]`), for `points` (the output's points in its session's alias order): one item
    /// per context set, the model or why it is refused. Records that hold no context set have
    /// none; a record that does not read is the batch's refusal.
    ///
    /// # Errors
    /// The writer is not open, or the format writes no templates.
    pub fn templates(
        &self,
        envelopes: &[Envelope],
        points: &TemplatePoints,
    ) -> Result<Batch<TemplateOutcome>, Error> {
        let reader = self
            .reader
            .clone()
            .ok_or(Error::Document("the writer is not open"))?;
        self.templates_from(reader, envelopes, points)
    }

    /// [`Writer::templates`] read from `reader` (one a batch of this writer left, or the one
    /// in force before the first of `envelopes`): each context set is read at its own position.
    /// The writer's own reader is left as it is.
    ///
    /// # Errors
    /// `reader` reads another log, or the format writes no templates.
    pub fn templates_from(
        &self,
        mut reader: ReadContext,
        envelopes: &[Envelope],
        points: &TemplatePoints,
    ) -> Result<Batch<TemplateOutcome>, Error> {
        if self
            .reader
            .as_ref()
            .is_some_and(|r| r.log() != reader.log())
        {
            return Err(Error::Document("the reader reads another log"));
        }
        // The format writes templates at all, whether or not a context set is among them.
        if self.profile.profile().templates.is_none() {
            return Err(Error::Document("the format writes no templates"));
        }
        let mut items = Vec::new();
        for envelope in envelopes {
            let at = envelope.id();
            match OutputRecord::from_envelope(envelope, self.contract.clone(), &mut reader) {
                Ok(record) => {
                    if let Some(snapshot) = record.context() {
                        items.push((at, encode_templates(&self.profile, Some(snapshot), points)?));
                    }
                }
                Err(e) => {
                    return Ok(Batch {
                        items,
                        refused: Some((at, e.to_string())),
                        not_sent: Vec::new(),
                        reader,
                        labelled: BTreeSet::new(),
                    });
                }
            }
        }
        Ok(Batch {
            items,
            refused: None,
            not_sent: Vec::new(),
            reader,
            labelled: BTreeSet::new(),
        })
    }

    /// The template form of `points` before any context set: no kinds, only each point's birth
    /// metric with no record yet (what a flat birth and a birth before the model is known
    /// carry).
    ///
    /// # Errors
    /// The format writes no templates.
    pub fn unrecorded(&self, points: &TemplatePoints) -> Result<TemplateOutcome, Error> {
        encode_templates(&self.profile, None, points)
    }

    fn each<T>(
        &self,
        envelopes: &[Envelope],
        encode: impl Fn(&OutputRecord) -> Result<Vec<T>, Refused>,
    ) -> Result<Batch<T>, Error> {
        let reader = self
            .reader
            .clone()
            .ok_or(Error::Document("the writer is not open"))?;
        Self::each_from(&self.read_as(), reader, envelopes, encode)
    }

    fn read_as(&self) -> ReadAs<'_> {
        ReadAs {
            profile: &self.profile,
            contract: &self.contract,
            site_name: self.site_name.as_deref(),
            admitted: self.admitted.as_deref(),
            measures: self.measures.as_deref(),
            labelled: &self.labelled,
        }
    }

    /// `record` carrying its channel's measure, and, when it is the first reading of a label
    /// the target does not hold yet (neither confirmed nor earlier in this batch), the number
    /// that label is written under; with the label's meaning and language then.
    fn measured(
        how: &ReadAs<'_>,
        batch: &BTreeSet<LabelKey>,
        record: OutputRecord,
    ) -> (OutputRecord, Option<LabelKey>) {
        let Some(measures) = how.measures else {
            return (record, None);
        };
        let record = record.measured(measures);
        let Some(key) = record.measure().map(crate::measures::Measured::key) else {
            return (record, None);
        };
        if how.labelled.contains(&key) || batch.contains(&key) {
            return (record, None);
        }
        match measures.number(&key) {
            Some(number) => (record.labelled(number, measures.version()), Some(key)),
            None => (record, None),
        }
    }

    fn each_from<T>(
        how: &ReadAs<'_>,
        mut reader: ReadContext,
        envelopes: &[Envelope],
        encode: impl Fn(&OutputRecord) -> Result<Vec<T>, Refused>,
    ) -> Result<Batch<T>, Error> {
        let mut items = Vec::with_capacity(envelopes.len());
        let mut not_sent = Vec::new();
        let mut labelled = BTreeSet::new();
        for envelope in envelopes {
            let at = envelope.id();
            let record =
                match OutputRecord::from_envelope(envelope, how.contract.clone(), &mut reader) {
                    Ok(record) => match how.admitted {
                        Some(ids) => record.named(how.site_name).admitted(ids),
                        None => record.named(how.site_name),
                    },
                    Err(e) => {
                        return Ok(Batch {
                            items,
                            refused: Some((at, e.to_string())),
                            not_sent,
                            reader,
                            labelled,
                        });
                    }
                };
            let (record, label) = Self::measured(how, &labelled, record);
            let result = match how.profile.disposition(&record) {
                Disposition::Written => encode(&record).map_err(|e| e.to_string()),
                Disposition::NotSent(why) => {
                    not_sent.push(NotSent {
                        at,
                        kind: record.kind_name().unwrap_or_default().to_owned(),
                        why: why.to_owned(),
                    });
                    continue;
                }
                Disposition::Refused(why) => Err(why),
            };
            match result {
                Ok(written) => {
                    items.extend(written.into_iter().map(|item| (at, item)));
                    labelled.extend(label);
                }
                Err(why) => {
                    return Ok(Batch {
                        items,
                        refused: Some((at, why)),
                        not_sent,
                        reader,
                        labelled,
                    });
                }
            }
        }
        Ok(Batch {
            items,
            refused: None,
            not_sent,
            reader,
            labelled,
        })
    }
}

/// The value-kind matrix every message output is held to (holes 55 and 58): each value kind with
/// its edge cases, sealed as readings, and what the shipped readable JSON profile writes for it.
#[cfg(feature = "test-support")]
pub mod matrix {
    use crate::seal::{Typed, seal};
    use kyubi_core::{
        ChannelAddress, DeviceId, Envelope, LogId, MonoNs, RawReading, Record, RunId,
        SourceChannel, TimestampMs,
    };

    /// Each value with what `readable-json@2` writes as `readable.value` (its rules: integers
    /// beyond ±2^53 as text, bytes as base64, JSON embedded, NaN and infinity as no value):
    /// `None` is no value, a recorded loss.
    #[must_use]
    pub fn json_values() -> Vec<(Typed, Option<serde_json::Value>)> {
        use serde_json::json;
        vec![
            (Typed::Bool(true), Some(json!(true))),
            (Typed::I8(i8::MIN), Some(json!(-128))),
            (Typed::U8(u8::MAX), Some(json!(255))),
            (Typed::I16(i16::MIN), Some(json!(-32768))),
            (Typed::U16(u16::MAX), Some(json!(65535))),
            (Typed::I32(i32::MIN), Some(json!(-2_147_483_648_i64))),
            (Typed::U32(u32::MAX), Some(json!(4_294_967_295_u64))),
            (Typed::I64(1 << 53), Some(json!(9_007_199_254_740_992_i64))),
            (Typed::I64((1 << 53) + 1), Some(json!("9007199254740993"))),
            (Typed::I64(i64::MIN), Some(json!("-9223372036854775808"))),
            (Typed::U64(u64::MAX), Some(json!("18446744073709551615"))),
            (Typed::F32(1.5), Some(json!(1.5))),
            (Typed::F64(-0.25), Some(json!(-0.25))),
            (Typed::F64(f64::NAN), None),
            (Typed::F64(f64::INFINITY), None),
            (Typed::F32(f32::NEG_INFINITY), None),
            (
                Typed::Utf8("ä \"q\" \\ \u{0}".into()),
                Some(json!("ä \"q\" \\ \u{0}")),
            ),
            (
                Typed::Json(r#"{"a":[1,9007199254740993],"b":"x"}"#.into()),
                Some(json!({"a": [1, "9007199254740993"], "b": "x"})),
            ),
            (Typed::Bytes(vec![0, 255, 7]), Some(json!("AP8H"))),
        ]
    }

    /// `values` sealed as readings of the shared evidence fixture's known point, after the
    /// context set that names it (`kyubi_context_contract::testing`), so every context field
    /// resolves: a loss among them is the value's own.
    ///
    /// # Panics
    /// The fixture's context set or the chain refuses (never for these values).
    #[must_use]
    #[allow(clippy::expect_used)]
    pub fn readings_in_context(values: &[Typed]) -> Vec<Envelope> {
        let mut chain = kyubi_core::Chain::new(kyubi_core::testing::sample_log());
        let mut context =
            kyubi_context_contract::testing::snapshot("approved-a", 1000, "temperature");
        context
            .transition(None)
            .expect("the fixture's context set opens");
        let mut out = vec![
            chain
                .append(Record::of(&context).expect("a context set record"))
                .expect("sealed"),
        ];
        for (n, value) in values.iter().enumerate() {
            let (encoding, payload) = seal(value);
            let at = 1_500 + i64::try_from(n).unwrap_or_default();
            let mut channel = kyubi_context_contract::testing::channel();
            channel.encoding = encoding;
            out.push(
                chain
                    .append(Record::RawPayload(RawReading {
                        channel,
                        payload,
                        run: RunId::new(1),
                        t_wall: TimestampMs::new(at),
                        t_mono: MonoNs::new(0),
                        t_origin: Some(TimestampMs::new(at)),
                        source_id: None,
                        source_quality: None,
                        late: None,
                    }))
                    .expect("sealed"),
            );
        }
        out
    }

    /// The plant model's rows of `snapshot` as the shipped `format` writes them: the set sealed
    /// in a log of its own (a fixture, for an output's tests of what it does with the rows).
    ///
    /// # Errors
    /// The format is not shipped, or the set does not seal or does not write as model rows.
    pub fn model_of(
        format: &str,
        snapshot: &kyubi_context_contract::context_rows::Snapshot,
    ) -> Result<crate::output::ModelSet, String> {
        let log = kyubi_core::testing::sample_log();
        let envelope = kyubi_core::Chain::new(log.clone())
            .append(Record::of(snapshot).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let mut writer = super::Writer::shipped(format)?;
        writer.open(log);
        let batch = writer.model(&[envelope]).map_err(|e| e.to_string())?;
        if let Some((_, why)) = batch.refused {
            return Err(why);
        }
        batch
            .items
            .into_iter()
            .next()
            .map(|(_, set)| set)
            .ok_or_else(|| format!("{format} writes no plant-model rows"))
    }

    /// `values` sealed as readings of `log`, one channel each, in order.
    ///
    /// # Panics
    /// A fixture name or the chain refuses (never for these values).
    #[must_use]
    #[allow(clippy::expect_used)]
    pub fn readings(log: &LogId, values: &[Typed]) -> Vec<Envelope> {
        let mut chain = kyubi_core::Chain::new(log.clone());
        values
            .iter()
            .enumerate()
            .map(|(n, value)| {
                let (encoding, payload) = seal(value);
                let at = 1_700_000_000_000 + i64::try_from(n).unwrap_or_default();
                chain
                    .append(Record::RawPayload(RawReading {
                        channel: SourceChannel {
                            device: DeviceId::new("matrix").expect("a device name"),
                            adapter: "fixture".into(),
                            address: ChannelAddress::new(format!("kind-{n}")).expect("an address"),
                            encoding,
                        },
                        payload,
                        run: RunId::new(1),
                        t_wall: TimestampMs::new(at + 1),
                        t_mono: MonoNs::new(0),
                        t_origin: Some(TimestampMs::new(at)),
                        source_id: None,
                        source_quality: None,
                        late: None,
                    }))
                    .expect("a sealed reading")
            })
            .collect()
    }

    /// Each written message's `readable.value` agrees with [`json_values`], a no-value one is
    /// a recorded loss and no other is: what every message output is held to.
    ///
    /// # Panics
    /// When a message writes a value otherwise.
    #[allow(clippy::expect_used)]
    pub fn assert_json_messages(messages: &[(kyubi_core::SeqId, crate::output::EncodedMessage)]) {
        let expected = json_values();
        assert_eq!(messages.len(), expected.len(), "one message per value");
        for ((_, m), (value, want)) in messages.iter().zip(&expected) {
            let body: serde_json::Value =
                serde_json::from_slice(m.bytes()).expect("a message is JSON");
            let got = &body["readable"]["value"];
            match want {
                Some(want) => {
                    assert_eq!(got, want, "{value:?}");
                    assert!(
                        !m.losses().iter().any(|l| l.field == "readable.value"),
                        "{value:?}: {:?}",
                        m.losses()
                    );
                }
                None => {
                    assert!(got.is_null(), "{value:?} written as {got}");
                    assert!(
                        m.losses().iter().any(|l| l.field == "readable.value"),
                        "{value:?}: no loss recorded"
                    );
                }
            }
        }
    }
}
