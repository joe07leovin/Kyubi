//! Opening a driver for one action of a profile file, and commands for it.
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]
use kyubi_adapter_contract::adapter_write::DriverOpen;
use kyubi_command_contract::command::CommandId;
use kyubi_command_contract::write::{NativeWrite, WriteTimeout};
use kyubi_core::{ChannelAddress, PayloadEncoding, SourceChannel};

pub fn point(action: &str) -> SourceChannel {
    SourceChannel {
        device: kyubi_core::DeviceId::new("system").unwrap(),
        adapter: "http-json-write".into(),
        address: ChannelAddress::new(action).unwrap(),
        encoding: PayloadEncoding::Json,
    }
}

pub fn frame(endpoint: &str, profile: &str) -> DriverOpen {
    DriverOpen {
        device: "system".into(),
        address: "a".into(),
        endpoint: endpoint.into(),
        state: String::new(),
        acknowledge_insecure: true,
        document: Some(format!(
            "[http_json_write]\nprofile = '{profile}'\nconnect_timeout_ms = '200'\ntimeout_ms = '800'\n"
        )),
        saved: None,
        encoding: Some("json".into()),
        secrets: Default::default(),
    }
}

pub fn secret(reference: &str) -> Result<String, String> {
    match reference {
        "env:USER" => Ok("alice".into()),
        "env:PASSWORD" => Ok("pw-SECRET-1".into()),
        "env:OPENMAINT_SESSION" => Ok("session-1".into()),
        _ => Err("unknown".into()),
    }
}

pub fn open(
    endpoint: &str,
    profile: &str,
    action: &str,
) -> Result<native_http_json_write::HttpJsonWriteDriver, String> {
    native_http_json_write::open(&point(action), &frame(endpoint, profile), &mut secret)
        .map(|(driver, _)| driver)
}

pub fn command(action: &str, parameters: &str) -> NativeWrite {
    NativeWrite::new(
        CommandId::new("c-1").unwrap(),
        point(action),
        0,
        WriteTimeout::from_millis(800).unwrap(),
    )
    .with_parameters(parameters.as_bytes().to_vec())
}
