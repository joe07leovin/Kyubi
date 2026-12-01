//! XML is data, never a document execution environment.
#![allow(clippy::unwrap_used)]
use kyubi_names::{Limits, xml::document};
fn limits() -> Limits {
    toml::from_str(include_str!(
        "../../../../connectors/template-names/policy.toml"
    ))
    .unwrap()
}
#[test]
fn mixed_text_and_entities_are_literal_in_source_order() {
    let node = document(
        "<a>left &amp; <b><![CDATA[mid]]></b> right &#65;</a>",
        limits(),
    )
    .unwrap();
    assert_eq!(node.content(), "left & mid right A");
}
#[test]
fn hostile_or_unsupported_xml_is_refused() {
    for text in [
        "<!DOCTYPE a [<!ENTITY x SYSTEM 'file:///secret'>]><a>&x;</a>",
        "<a x='1' x='2'/>",
        "<a/><b/>",
        "<missing:a/>",
        "<?xml version='1.0' encoding='UTF-16'?><a/>",
        "<a>&undefined;</a>",
        "<a><b></a>",
    ] {
        assert!(document(text, limits()).is_err(), "accepted {text}");
    }
    let mut tiny = limits();
    tiny.xml_depth = std::num::NonZeroUsize::new(1).unwrap();
    assert!(document("<a><b/></a>", tiny).is_err());
}
