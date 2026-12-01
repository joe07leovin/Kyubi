//! TLS to a real PostgreSQL server whose certificate comes from a private authority: the proofs
//! that moving from the operating system's TLS library to rustls (ring, the system trust store)
//! changed nothing a plant relies on.
//!   (a) `sslmode=require` connects and the server reports a TLS session;
//!   (b) a SCRAM-SHA-256 login with `channel_binding=require` succeeds, which only happens when
//!       tls-server-end-point binding works over rustls;
//!   (c) a certificate from an authority nobody trusts is refused;
//!   (d) `sslmode=disable` sends no TLS at all, and the server reports none.
//! Run: cargo test -p native-postgres --test main -- tls_walk:: --ignored --nocapture
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
use kyubi_security::issue::{Identity, KeyUsages, Request as CertificateRequest};
use std::time::{Duration, UNIX_EPOCH};
use tokio_postgres::config::{ChannelBinding, SslMode};

fn issue(subject: &str, ca: bool, issuer: Option<&Identity>) -> Identity {
    Identity::issue(
        &CertificateRequest {
            subject,
            not_before: UNIX_EPOCH + Duration::from_secs(1_577_836_800),
            not_after: UNIX_EPOCH + Duration::from_secs(1_893_456_000),
            serial: 0,
            ca,
            key_usage: if ca {
                KeyUsages::KeyCertSign.into()
            } else {
                KeyUsages::DigitalSignature.into()
            },
            extended: if ca { &[] } else { &["1.3.6.1.5.5.7.3.1"] },
            dns: if ca { &[] } else { &["localhost"] },
            ips: if ca {
                &[]
            } else {
                &[std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)]
            },
            uris: &[],
        },
        2048,
        issuer,
    )
    .unwrap()
}

fn config(port: u16, mode: SslMode, binding: ChannelBinding) -> tokio_postgres::Config {
    let mut config = tokio_postgres::Config::new();
    config
        .host("127.0.0.1")
        .port(port)
        .dbname("example")
        .user("owner")
        .password("owner-pass")
        .ssl_mode(mode)
        .channel_binding(binding)
        .connect_timeout(Duration::from_secs(10));
    config
}

async fn tls_session(
    port: u16,
    roots: &[Vec<u8>],
    binding: ChannelBinding,
) -> Result<bool, tokio_postgres::Error> {
    let connector = native_postgres::tls_connector(roots).unwrap();
    let (client, connection) = config(port, SslMode::Require, binding)
        .connect(connector)
        .await?;
    let task = tokio::spawn(connection);
    let row = client
        .query_one(
            "select ssl from pg_stat_ssl where pid = pg_backend_pid()",
            &[],
        )
        .await?;
    drop(client);
    task.await.unwrap().unwrap();
    Ok(row.get(0))
}

#[tokio::test]
#[ignore = "needs an installed PostgreSQL major (initdb)"]
async fn a_private_authority_scram_channel_binding_refusal_and_plain_text_behave() {
    let Some(bin) = super::majors::bin_dirs().into_iter().next() else {
        panic!("no PostgreSQL installed: set KYUBI_POSTGRES_BIN_DIRS");
    };
    let authority = issue("CN=Fixture CA", true, None);
    let server_identity = issue("CN=localhost", false, Some(&authority));
    let stranger = issue("CN=Stranger CA", true, None);
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("server.crt"),
        server_identity.certificate_pem().unwrap(),
    )
    .unwrap();
    std::fs::write(
        directory.path().join("server.key"),
        server_identity.private_key_pem().unwrap().as_bytes(),
    )
    .unwrap();
    let (server, port) = super::majors::start(&bin, Some(directory.path()));
    let authority_pem = vec![authority.certificate_pem().unwrap().into_bytes()];

    // (a) require, the authority given as an extra root.
    assert!(
        tls_session(port, &authority_pem, ChannelBinding::Disable)
            .await
            .unwrap(),
        "(a) the server reports a TLS session"
    );
    // (b) SCRAM with channel binding required.
    assert!(
        tls_session(port, &authority_pem, ChannelBinding::Require)
            .await
            .unwrap(),
        "(b) SCRAM-SHA-256 channel binding over rustls"
    );
    // (c) the same server, authority not trusted: refused, with binding or without.
    for binding in [ChannelBinding::Disable, ChannelBinding::Require] {
        assert!(
            tls_session(port, &[], binding).await.is_err(),
            "(c) a certificate from an unknown authority is refused"
        );
    }
    let other = vec![stranger.certificate_pem().unwrap().into_bytes()];
    assert!(
        tls_session(port, &other, ChannelBinding::Disable)
            .await
            .is_err(),
        "(c) a different authority's root does not vouch for it"
    );
    // (d) disable: no TLS is sent, and the server sees none.
    let (client, connection) = config(port, SslMode::Disable, ChannelBinding::Disable)
        .connect(tokio_postgres::NoTls)
        .await
        .unwrap();
    let task = tokio::spawn(connection);
    let row = client
        .query_one(
            "select exists (select 1 from pg_stat_ssl where pid = pg_backend_pid() and ssl)",
            &[],
        )
        .await
        .unwrap();
    assert!(!row.get::<_, bool>(0), "(d) sslmode=disable carries no TLS");
    drop(client);
    task.await.unwrap().unwrap();
    drop(server);
}
