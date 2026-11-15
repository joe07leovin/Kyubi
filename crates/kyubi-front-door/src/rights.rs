//! No embedded role vocabulary: every grant comes from captured settings.
use kyubi_engine_api::{Caller, Error, Group, Name};
use std::collections::BTreeMap;
pub(crate) fn check(
    roles: &BTreeMap<Name, Vec<Group>>,
    caller: &Caller,
    group: Group,
) -> Result<(), Error> {
    caller
        .role
        .as_ref()
        .and_then(|r| roles.get(r))
        .filter(|grants| grants.contains(&group))
        .map(|_| ())
        .ok_or(Error::Forbidden)
}
