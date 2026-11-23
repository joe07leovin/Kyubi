//! `syntax_check`: a text checked against the grammar of the place it is typed in (setup tags,
//! rule sentences, Ask), with the model's real names from the prepared mapping (its tags and
//! the plant's nodes) as the syntax engine's name port. Grammar packs come from `syntax/`
//! beside the configuration when the site has its own, else the shipped ones.
use super::*;

/// The model's names as the syntax engine reads them: the mapping's tags and the plant's nodes.
struct ModelNames<'a>(&'a Prepared);

impl kyubi_syntax::Names for ModelNames<'_> {
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .0
            .rows
            .iter()
            .map(|row| row.source_name().to_owned())
            .chain(self.0.nodes.keys().map(|id| id.as_str().to_owned()))
            .collect();
        names.sort();
        names.dedup();
        names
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
        let checked = kyubi_syntax::check(&grammar, &model, &settings, text, cursor);
        Ok(api::SyntaxView {
            grammar: grammar.name,
            tokens: checked
                .tokens
                .into_iter()
                .map(|t| api::SyntaxToken {
                    start: t.span.start,
                    end: t.span.end,
                    segment: t.segment,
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
        })
    }
}
