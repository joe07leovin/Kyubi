//! `syntax_check`: a text checked against the grammar of the place it is typed in (setup tags,
//! rule sentences, Ask), with the model's real names from the prepared mapping (its tags and
//! the plant's nodes) as the syntax engine's name port. Grammar packs come from `syntax/`
//! beside the configuration when the site has its own, else the shipped ones.
use super::*;
use std::collections::BTreeSet;

/// The model's names as the syntax engine reads them: the mapping's tags and the plant's nodes.
struct ModelNames<'a>(&'a Prepared);

impl kyubi_syntax::Names for ModelNames<'_> {
    fn names(&self) -> Vec<(String, Option<String>)> {
        let p = self.0;
        // A tag's label is its place when confirmed, with its unit.
        let place = |row: &RawMappingRow| {
            let mut parts: Vec<&str> = p
                .columns
                .iter()
                .map(|c| row.cell(&c.column).trim())
                .filter(|v| !v.is_empty())
                .collect();
            parts.dedup();
            let unit = row.uom.trim();
            let text = parts.join(", ");
            match (text.is_empty(), unit.is_empty()) {
                (true, _) => None,
                (false, true) => Some(text),
                (false, false) => Some(format!("{text} · {unit}")),
            }
        };
        let mut names: BTreeMap<String, Option<String>> = BTreeMap::new();
        for row in &p.rows {
            let label = (!is_unsure(row)).then(|| place(row)).flatten();
            names.entry(row.source_name().to_owned()).or_insert(label);
        }
        for id in p.nodes.keys() {
            names.entry(id.as_str().to_owned()).or_insert(None);
        }
        names.into_iter().collect()
    }
}

fn place(context: api::SyntaxContext) -> &'static str {
    match context {
        api::SyntaxContext::Ask => "ask",
        api::SyntaxContext::Rule => "rule",
        api::SyntaxContext::Setup => "setup",
    }
}

impl Ports {
    /// The model as names, built once per mapping change.
    fn syntax_model(
        &self,
        settings: &kyubi_syntax::Settings,
    ) -> Result<Arc<kyubi_syntax::Model>, api::Error> {
        let p = self.prepared()?;
        let mut held = self.syntax.lock().map_err(|_| api::Error::Unavailable)?;
        if let Some((view, model)) = held.as_ref()
            && *view == p.view
        {
            return Ok(model.clone());
        }
        let model = Arc::new(kyubi_syntax::Model::from_names(&ModelNames(&p), settings));
        *held = Some((p.view, model.clone()));
        Ok(model)
    }

    pub(super) fn syntax_check(
        &self,
        text: &str,
        context: api::SyntaxContext,
        cursor: usize,
    ) -> Result<api::SyntaxView, api::Error> {
        let settings = kyubi_syntax::Settings::for_config(&self.config).map_err(|e| {
            tracing::warn!("syntax settings refused: {e}");
            api::Error::Unavailable
        })?;
        let grammar_name = settings
            .contexts
            .get(place(context))
            .ok_or(api::Error::Unsupported)?;
        let own = self.config.with_file_name("syntax");
        let folder = if own.join(format!("{grammar_name}.toml")).is_file() {
            own
        } else {
            kyubi_collector::deploy_folder::data_folder("syntax", "packs")
                .map(|f| f.join("packs"))
                .ok_or(api::Error::Unavailable)?
        };
        let grammar =
            kyubi_syntax::Grammar::named(&folder, grammar_name, &settings).map_err(|e| {
                tracing::warn!("grammar pack refused: {e}");
                api::Error::Unavailable
            })?;
        let model = self.syntax_model(&settings)?;
        let checked = match (grammar.kind, grammar.tags.as_deref()) {
            // Free text: its tag-like words read with the tag grammar the scan names.
            (kyubi_syntax::pack::Kind::Scan, Some(tags)) => {
                let tags = kyubi_syntax::Grammar::named(&folder, tags, &settings)
                    .or_else(|_| {
                        kyubi_collector::deploy_folder::data_folder("syntax", "packs")
                            .ok_or_else(|| kyubi_syntax::Refused("no packs".into()))
                            .and_then(|f| {
                                kyubi_syntax::Grammar::named(&f.join("packs"), tags, &settings)
                            })
                    })
                    .map_err(|e| {
                        tracing::warn!("grammar pack refused: {e}");
                        api::Error::Unavailable
                    })?;
                kyubi_syntax::scan(&grammar, &tags, &model, &settings, text, cursor)
            }
            _ => kyubi_syntax::check(&grammar, &model, &settings, text, cursor),
        };
        let mut view = api::SyntaxView {
            grammar: grammar.name,
            tokens: checked
                .tokens
                .into_iter()
                .map(|t| api::SyntaxToken {
                    start: t.span.start,
                    end: t.span.end,
                    segment: t.segment,
                    text: t.text,
                    meaning: t.meaning,
                })
                .collect(),
            diagnostics: checked
                .diagnostics
                .into_iter()
                .map(|d| api::SyntaxDiagnostic {
                    severity: match d.severity {
                        kyubi_syntax::Severity::Error => api::SyntaxSeverity::Error,
                        kyubi_syntax::Severity::Warning => api::SyntaxSeverity::Warning,
                        kyubi_syntax::Severity::Info => api::SyntaxSeverity::Info,
                    },
                    start: d.span.start,
                    end: d.span.end,
                    message: d.message,
                    did_you_mean: d.did_you_mean,
                    fix: d.fix,
                })
                .collect(),
            suggestions: checked
                .suggestions
                .into_iter()
                .map(|s| api::SyntaxSuggestion {
                    offer: match s.offer {
                        kyubi_syntax::Offer::Name => "name",
                        kyubi_syntax::Offer::Separator => "separator",
                        kyubi_syntax::Offer::Number => "number",
                        kyubi_syntax::Offer::Token => "token",
                    }
                    .to_owned(),
                    insert: s.insert,
                    label: s.label,
                })
                .collect(),
            not_shown: checked.not_shown,
        };
        if matches!(context, api::SyntaxContext::Ask)
            && let Some(site) = &self.vocabulary
        {
            let prefix = text
                .get(..cursor)
                .unwrap_or_default()
                .split_whitespace()
                .last()
                .unwrap_or_default();
            let terms = site
                .terms(prefix, None, settings.suggestions)
                .map_err(|_| api::Error::Unavailable)?;
            let mut suggestions: Vec<_> = terms
                .into_iter()
                .map(|t| api::SyntaxSuggestion {
                    offer: "name".into(),
                    insert: t.label,
                    label: t.name,
                })
                .collect();
            suggestions.extend(view.suggestions);
            view.not_shown += suggestions.len().saturating_sub(settings.suggestions);
            suggestions.truncate(settings.suggestions);
            view.suggestions = suggestions;
        }
        Ok(view)
    }

    /// A rule's sentence checked as the screen checks it: the errors (a name the model does not
    /// have, a name that is not valid) in plain words, and the valid names not in the model
    /// yet (placeholders) it waits for.
    pub(crate) fn rule_names(&self, sentence: &str) -> Result<RuleNames, api::Error> {
        let checked = self.syntax_check(sentence, api::SyntaxContext::Rule, sentence.len())?;
        let mut names = RuleNames::default();
        for d in checked.diagnostics {
            let text = sentence.get(d.start..d.end).unwrap_or_default().trim();
            match d.severity {
                api::SyntaxSeverity::Error => names.errors.push(if text.is_empty() {
                    d.message
                } else {
                    format!("{text}: {}", d.message)
                }),
                api::SyntaxSeverity::Warning
                    if !text.is_empty() && !names.waiting_for.iter().any(|n| n == text) =>
                {
                    names.waiting_for.push(text.to_owned());
                }
                _ => {}
            }
        }
        Ok(names)
    }

    /// The model's names now: every tag and node the syntax engine reads.
    pub(crate) fn model_names(&self) -> Result<BTreeSet<String>, api::Error> {
        let p = self.prepared()?;
        Ok(kyubi_syntax::Names::names(&ModelNames(&p))
            .into_iter()
            .map(|(name, _)| name)
            .collect())
    }
}

/// What a rule's sentence names, checked.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct RuleNames {
    /// Each error, in plain words; a rule with any is not kept.
    pub errors: Vec<String>,
    /// Valid names the model does not have yet; the rule waits for them.
    pub waiting_for: Vec<String>,
}
