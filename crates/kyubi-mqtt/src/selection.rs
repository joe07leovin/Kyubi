use crate::PointPath;
use kyubi_core::{Isa95Path, Isa95Segment, connection_setup::SetupDraft};
use kyubi_sink_process::Error;
#[derive(Clone, Default)]
pub(crate) struct Selection {
    allow: Vec<Vec<Isa95Segment>>,
    deny: Vec<Vec<Isa95Segment>>,
    publish_unmapped: bool,
}
impl Selection {
    pub(crate) fn parse(settings: &SetupDraft) -> Result<Self, Error> {
        let prefixes = |key: &str| -> Result<Vec<Vec<Isa95Segment>>, Error> {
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
                        .map(|s| Isa95Segment::new(s).map_err(|_| Error::Protocol))
                        .collect::<Result<Vec<_>, _>>()?;
                    // Six is the immutable canonical path shape, not a deployment count.
                    const PATH_LEVELS: usize = 6;
                    if segments.is_empty() || segments.len() > PATH_LEVELS {
                        return Err(Error::Protocol);
                    }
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
    fn mapped(&self, path: &Isa95Path) -> bool {
        let segments = [
            path.enterprise(),
            path.site(),
            path.area(),
            path.unit(),
            path.equipment(),
            path.signal(),
        ];
        let matches = |prefix: &Vec<Isa95Segment>| {
            prefix.len() <= segments.len() && prefix.iter().zip(segments).all(|(a, b)| a == b)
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
            PointPath::Mapped(Isa95Path::new(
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
