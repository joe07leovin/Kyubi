//! The OPC UA write driver against a tiny writable OPC UA server (writable_server.py, asyncua):
//! one write per command, in the OPC UA type the point's datatype names; a value the node's
//! type refuses is rejected by the server, not sent twice. Needs Python with asyncua:
//! `KYUBI_TEST_OPCUA_PYTHON=/path/to/python cargo test -p kyubi-opcua-write --test main -- simulator:: --ignored`.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_command_contract::command::{CommandId, CommandRequest, value};
use kyubi_command_contract::write::{NativeWrite, WriteDriver, WriteOutcome, WriteTimeout};
use kyubi_core::{ChannelAddress, PayloadEncoding};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

fn command(id: &str, node: &str, encoding: PayloadEncoding, n: f64) -> NativeWrite {
    let fixture = kyubi_command_contract::testing::request(id);
    let mut target = fixture.target().clone();
    target.adapter = "opcua".into();
    target.encoding = encoding;
    target.address = ChannelAddress::new(format!("nsu=urn:kyubi:write-test;s={node}")).unwrap();
    let request = CommandRequest::new(
        CommandId::new(id).unwrap(),
        target,
        value::from_number(encoding, n).unwrap(),
        fixture.context().clone(),
    )
    .unwrap();
    NativeWrite::from_request(&request, WriteTimeout::from_millis(10_000).unwrap())
}

#[ignore = "needs Python with asyncua: set KYUBI_TEST_OPCUA_PYTHON and run with --ignored"]
#[tokio::test(flavor = "multi_thread")]
async fn each_datatype_is_written_once_as_its_opc_ua_type() {
    let python = std::env::var_os("KYUBI_TEST_OPCUA_PYTHON")
        .expect("set KYUBI_TEST_OPCUA_PYTHON to Python with asyncua installed");
    let mut server = Command::new(python)
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/writable_server.py"
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(server.stdout.take().unwrap()).lines();
    let ready = lines.next().unwrap().unwrap();
    let port = ready.strip_prefix("READY ").expect("server did not start");
    let pki = tempfile::tempdir().unwrap();
    let endpoint = format!("opc.tcp://127.0.0.1:{port}");
    // One driver per point, as the gateway opens them.
    let driver = |command: &NativeWrite| {
        kyubi_opcua_write::OpcUaWriteDriver::demo(
            endpoint.clone(),
            command.target().clone(),
            pki.path().to_owned(),
            true,
        )
        .unwrap()
    };
    for (id, node, encoding, n, seen) in [
        (
            "w-1",
            "SpeedSP",
            PayloadEncoding::I16Be,
            -5.0,
            "WRITTEN SpeedSP -5",
        ),
        (
            "w-2",
            "TempSP",
            PayloadEncoding::F32Be,
            21.5,
            "WRITTEN TempSP 21.5",
        ),
        (
            "w-3",
            "Enable",
            PayloadEncoding::Bool,
            1.0,
            "WRITTEN Enable True",
        ),
    ] {
        let command = command(id, node, encoding, n);
        let outcome = driver(&command).write(&command).await;
        assert!(
            matches!(outcome, WriteOutcome::Accepted(_)),
            "{id}: {outcome:?}"
        );
        assert_eq!(lines.next().unwrap().unwrap(), seen);
    }
    // A Double written to the Int16 node: the server refuses it; nothing changes there.
    let wrong = command("w-4", "SpeedSP", PayloadEncoding::F64Be, 7.0);
    let outcome = driver(&wrong).write(&wrong).await;
    assert!(matches!(outcome, WriteOutcome::Rejected(_)), "{outcome:?}");
    drop(server.stdin.take().map(|mut s| s.flush()));
    let _ = server.kill();
    let _ = server.wait();
}
