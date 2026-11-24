//! Presentation projection of explicitly selected dictionary packs; no file loader or fallback.
use kyubi_context::mapping_workbook::{AllowedTerm, AllowedValues};
use kyubi_context::{dictionary_pack::Dictionary, mapping_ontology::Ontology};
/// Captured dictionary semantics; an absent selection means no hints.
pub fn selected(dictionary: Option<&Dictionary>) -> Ontology {
    dictionary
        .map(|d| d.ontology.clone())
        .unwrap_or_else(|| Ontology::new(vec![], vec![], vec![]))
}
/// Described vocabulary for the workbook, sourced from the same captured selection.
pub fn allowed_values(dictionary: Option<&Dictionary>) -> AllowedValues {
    let Some(dictionary) = dictionary else {
        return AllowedValues::default();
    };
    let terms = |items: &[kyubi_context::mapping_ontology::Term]| {
        items
            .iter()
            .map(|t| AllowedTerm {
                name: t.name.clone(),
                description: dictionary
                    .descriptions
                    .get(&t.name)
                    .cloned()
                    .unwrap_or_default(),
                parent: t.parent.clone().unwrap_or_default(),
            })
            .collect()
    };
    AllowedValues {
        equipment_classes: terms(dictionary.ontology.classes()),
        signal_properties: terms(dictionary.ontology.properties()),
        units: dictionary.ontology.units().to_vec(),
    }
}
/// One selected machine kind or quantity, with its meaning.
pub struct TermInfo {
    /// Its name.
    pub name: String,
    /// What it means.
    pub description: String,
    /// The kind it belongs to, if any.
    pub parent: Option<String>,
    /// Other names for it.
    pub synonyms: Vec<String>,
}
/// Selected dictionary details for the existing reference screen/command.
pub struct OntologyInfo {
    /// The dictionary's id.
    pub id: String,
    /// Its version.
    pub version: String,
    /// The machine kinds it selects.
    pub machine_types: Vec<TermInfo>,
    /// The quantities it selects.
    pub measures: Vec<TermInfo>,
    /// The loaded dictionary.
    pub ontology: Ontology,
}
/// Even an empty selection has a valid, empty reference view.
pub fn info(dictionary: Option<&Dictionary>) -> Option<OntologyInfo> {
    let empty = Dictionary::default();
    let d = dictionary.unwrap_or(&empty);
    let terms = |items: &[kyubi_context::mapping_ontology::Term]| {
        items
            .iter()
            .map(|t| TermInfo {
                name: t.name.clone(),
                description: d.descriptions.get(&t.name).cloned().unwrap_or_default(),
                parent: t.parent.clone(),
                synonyms: t.synonyms.clone(),
            })
            .collect()
    };
    Some(OntologyInfo {
        id: d.id.clone(),
        version: d.version.clone(),
        machine_types: terms(d.ontology.classes()),
        measures: terms(d.ontology.properties()),
        ontology: d.ontology.clone(),
    })
}
/// The sample dictionary (ONT-001) the tests use.
#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::expect_used)]
pub fn test_dictionary() -> Dictionary {
    Dictionary::load(
        &crate::deploy_folder::data_folder("context", "dictionary")
            .expect("sample dictionary folder")
            .join("dictionary"),
        &["ONT-001".into()],
        crate::settings::bootstrap().runtime.runtime_input_max_bytes,
    )
    .expect("valid sample dictionary")
}
/// The sample dictionary's ontology.
#[cfg(any(test, feature = "test-support"))]
pub fn shipped() -> Ontology {
    test_dictionary().ontology
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_selection_has_no_hints_or_workbook_words() {
        assert!(selected(None).classes().is_empty());
        assert!(allowed_values(None).equipment_classes.is_empty());
    }
    #[test]
    fn selected_sample_preserves_terms() {
        let d = test_dictionary();
        assert_eq!(
            selected(Some(&d)).suggest_class(None, "TK-201").as_deref(),
            Some("tank")
        );
    }
}
