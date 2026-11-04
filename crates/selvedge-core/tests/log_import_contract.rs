//! Runs the shared `LogImport` contract against the in-memory fake.
//! The WAL's import mode runs the same suite in M1 step 6.

use selvedge_core::testing::{InMemoryImportFixture, log_import_contract};

#[tokio::test]
async fn in_memory_import_log_meets_the_contract() {
    log_import_contract(InMemoryImportFixture::default()).await;
}
