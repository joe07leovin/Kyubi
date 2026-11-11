use crate::PointPath;
use kyubi_core::connection_setup::SetupDraft;
use kyubi_core::context::ResolvedContext;
use kyubi_sink_process::Error;
#[derive(Clone, Default)]
pub(crate) struct Selection {
    allow: Vec<Vec<String>>,
    deny: Vec<Vec<String>>,
    publish_unmapped: bool,
}
impl Selection {
    pub(crate) fn parse(settings: &SetupDraft) -> Result<Self, Error> {
        let prefixes = |key: &str| -> Result<Vec<Vec<String>>, Error> {
            settings
                .values
                .get(key)
                .map(String::as_str)
                .unwrap_or("")
                .split(',')
                .filter(|text| !text.trim().is_empty())
                .map(|text| {
                    let segments = text
                        .trim()
                        .trim_matches('/')
                        .split('/')
                        .map(|s| {
                            if s.is_empty() || s.contains(['+', '#', '\0']) {
                                Err(Error::Protocol)
                            } else {
                                Ok(s.to_owned())
                            }
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok(segments)
                })
                .collect()
        };
        Ok(Self {
            allow: prefixes("allow")?,
            deny: prefixes("deny")?,
            publish_unmapped: settings
                .values
                .get("publish_unmapped")
                .map(String::as_str)
                .unwrap_or("false")
                .parse()
                .map_err(|_| Error::Protocol)?,
        })
    }
    fn mapped(&self, path: &ResolvedContext) -> bool {
        let segments: Vec<_> = path.topic.split('/').collect();
        let matches = |prefix: &Vec<String>| {
            prefix.len() <= segments.len() && prefix.iter().zip(&segments).all(|(a, b)| a == b)
        };
        (self.allow.is_empty() || self.allow.iter().any(matches)) && !self.deny.iter().any(matches)
    }
    pub(crate) fn admits(&self, point: &PointPath, structured: bool) -> bool {
        match point {
            PointPath::Mapped(path) => self.mapped(path),
            PointPath::Unmapped { .. } => !structured && self.publish_unmapped,
        }
    }
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kyubi_context::{Isa95Path, Isa95Segment};
    #[test]
    fn unmapped_requires_explicit_opt_in_and_deny_wins_on_whole_segments() {
        let mut draft = SetupDraft {
            adapter: "fixture".into(),
            values: Default::default(),
        };
        let point = PointPath::unmapped(
            &kyubi_core::DeviceId::new("device").unwrap(),
            &kyubi_core::ChannelAddress::new("address").unwrap(),
        )
        .unwrap();
        assert!(!Selection::parse(&draft).unwrap().admits(&point, false));
        draft
            .values
            .insert("publish_unmapped".into(), "true".into());
        assert!(Selection::parse(&draft).unwrap().admits(&point, false));
        assert!(!Selection::parse(&draft).unwrap().admits(&point, true));
        draft.values.insert("allow".into(), "company/site".into());
        draft
            .values
            .insert("deny".into(), "company/site/area".into());
        let path = |area: &str| {
            PointPath::mapped(Isa95Path::new(
                Isa95Segment::new("company").unwrap(),
                Isa95Segment::new("site").unwrap(),
                Isa95Segment::new(area).unwrap(),
                Isa95Segment::new("unit").unwrap(),
                Isa95Segment::new("equipment").unwrap(),
                Isa95Segment::new("signal").unwrap(),
            ))
        };
        assert!(
            !Selection::parse(&draft)
                .unwrap()
                .admits(&path("area"), false)
        );
        assert!(
            Selection::parse(&draft)
                .unwrap()
                .admits(&path("area-other"), false)
        );
    }
}
