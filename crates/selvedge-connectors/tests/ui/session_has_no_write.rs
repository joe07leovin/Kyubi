// `ReadOnlySession` has no `write`, neither its own nor through `Deref`.
use opcua::types::WriteValue;
use selvedge_connectors::opcua::ReadOnlySession;

async fn write(session: &ReadOnlySession) {
    let _ = session.write(&[WriteValue::default()]).await;
}

fn main() {
    let _ = write;
}
