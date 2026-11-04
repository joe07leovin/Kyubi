// `ReadOnlySession` has no `call`: a method call can change the plant.
//
// What this proves: `call` resolves to no method on the wrapper, neither its
// own nor one reached through `Deref` to the library's session (error E0599).
// rustc words the error oddly: finding no method named `call`, it suggests
// calling the reference itself as a function, hence `Fn<_>` in the
// `.stderr`. That wording is about the missing method, not about closures;
// if a `call` method existed, this file would compile and the test would fail.
use opcua::types::CallMethodRequest;
use selvedge_connectors::opcua::ReadOnlySession;

async fn call(session: &ReadOnlySession) {
    let _ = session.call(vec![CallMethodRequest::default()]).await;
}

fn main() {
    let _ = call;
}
