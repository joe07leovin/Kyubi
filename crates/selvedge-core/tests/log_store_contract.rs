//! Runs the shared `LogStore` contract against the in-memory fake.
//! The WAL runs the same suite in M1.

use selvedge_core::testing::{InMemoryFixture, log_store_contract};

#[tokio::test]
async fn in_memory_log_store_meets_the_contract() {
    log_store_contract(InMemoryFixture).await;
}
