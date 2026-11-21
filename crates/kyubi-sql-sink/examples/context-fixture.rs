//! Generate sealed context and ordinary readings for independent destination checks.
#![allow(clippy::unwrap_used)]
fn main() {
    let dir = std::path::PathBuf::from(std::env::args_os().nth(1).unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    for envelope in kyubi_context_contract::testing::evidence() {
        std::fs::write(
            dir.join(format!("sealed-{}.bin", envelope.id().get())),
            envelope.to_bytes(),
        )
        .unwrap();
    }
}
