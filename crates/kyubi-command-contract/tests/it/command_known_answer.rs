#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! Independent Python vectors for ADR 0002 amendment 9; old vectors stay frozen.
use kyubi_command_contract::testing as f;
use kyubi_core::{Chain, Envelope, Hash32};
fn fixture(name: &str) -> &'static str {
    include_str!("../fixtures/command-v1.txt")
        .lines()
        .find_map(|line| {
            let (key, value) = line.split_once(' ')?;
            (key == name).then_some(value)
        })
        .unwrap()
}
fn bytes(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
        .collect()
}
#[test]
fn command_storage_hashes_and_genesis_match_the_independent_spec() {
    assert_eq!(
        f::log().genesis(),
        fixture("command_genesis").parse::<Hash32>().unwrap()
    );
    let mut chain = Chain::new(f::log());
    for (i, record) in f::records().into_iter().enumerate() {
        let sealed = chain.append(record).unwrap();
        assert_eq!(
            *sealed.hash(),
            fixture(&format!("command_env{}", i + 1))
                .parse::<Hash32>()
                .unwrap()
        );
        let expected = bytes(fixture(&format!("command_stored{}", i + 1)));
        assert_eq!(sealed.to_bytes(), expected);
        assert_eq!(Envelope::decode(&expected).unwrap(), sealed);
    }
}
