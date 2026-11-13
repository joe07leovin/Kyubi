//! Replace the simulator; keep the unchanged shared write suite.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::BoxFuture;
use kyubi_gateway::conformance::{Fixture, Simulator};
use std::sync::Arc;

const ADDRESS: &str = "register-1";

struct Loopback {
    endpoint: String,
    device: Arc<template_write::Device>,
}
impl Simulator for Loopback {
    fn endpoint(&self) -> String {
        self.endpoint.clone()
    }
    fn address(&self) -> String {
        ADDRESS.into()
    }
    fn read(&self) -> Option<i64> {
        self.device.read(ADDRESS)
    }
    fn writes(&self) -> u64 {
        self.device.writes()
    }
    fn cut_next_write(&self) {
        self.device.cut_next_write();
    }
    fn hold_next_write(&self) {
        self.device.hold_next_write();
    }
}
struct Package;
impl Fixture for Package {
    fn executable(&self) -> std::path::PathBuf {
        env!("CARGO_BIN_EXE_template-write").into()
    }
    fn manifest(
        &self,
        path: String,
        sha256: String,
        bytes: u64,
    ) -> Result<kyubi_core::adapter::AdapterManifest, String> {
        template_write::manifest(path, sha256, bytes)
    }
    fn simulate(&self) -> BoxFuture<'_, Arc<dyn Simulator>> {
        Box::pin(async {
            let policy = template_write::policy().unwrap();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = listener.local_addr().unwrap().to_string();
            let device = template_write::Device::new(ADDRESS, policy.initial_value);
            tokio::spawn(template_write::simulate(
                listener,
                device.clone(),
                policy.line_bytes,
            ));
            Arc::new(Loopback { endpoint, device }) as Arc<dyn Simulator>
        })
    }
}

kyubi_gateway::write_contract_tests!(Package);
