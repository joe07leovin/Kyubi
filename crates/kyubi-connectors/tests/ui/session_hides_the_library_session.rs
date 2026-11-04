// The library's session inside `ReadOnlySession` cannot be reached, so its
// write paths cannot be either.
use kyubi_connectors::opcua::ReadOnlySession;

fn inner(session: &ReadOnlySession) {
    let _ = &session.inner;
}

fn main() {
    let _ = inner;
}
