//! What a document's own words mean in the selected dictionary. A reader keeps the word its
//! source wrote; here it is resolved to the concept's permanent number through the sources the
//! dictionary itself records (the publication and its identifier), never through a label.
use kyubi_context::dictionary_pack::Dictionary;
use kyubi_engine_api as api;

/// Fill `meaning` where the finding's reader is named after a publication the dictionary took
/// the word from. A word it did not take stays as written, for a person to decide.
pub(super) fn name<'a>(
    dictionary: Option<&Dictionary>,
    findings: impl Iterator<Item = &'a mut api::DocumentFindingView>,
) {
    let Some(dictionary) = dictionary else {
        return;
    };
    for finding in findings {
        finding.meaning = dictionary
            .concept_named_by(
                &finding.how,
                finding.relation.as_deref().unwrap_or(&finding.value),
            )
            .and_then(|(id, _)| {
                Some(api::FindingMeaning {
                    id: id.get(),
                    label: dictionary.base_wording(id)?.label.clone(),
                })
            });
    }
}
