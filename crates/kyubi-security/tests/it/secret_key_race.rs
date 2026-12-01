//! Audit N05: two processes opening a new secret store at once make one key between them.
//! Each child opener is held where it has seen no key until both have; then both go on, each
//! keeps its own EXAMPLE secret, and a third opening reads both. A key file that is there but
//! is not a key (a crash, a damaged copy) is refused, never replaced by a new key.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufRead as _, Write as _};
use std::num::NonZeroUsize;
use std::process::{Command, Stdio};

use kyubi_credentials::CredentialProvider as _;
use kyubi_security::secret_store::SecretStore;

const LIMIT: NonZeroUsize = NonZeroUsize::new(64).unwrap();

/// The child: run only when started by the race below.
#[test]
fn child_opens_the_store_after_seeing_no_key() {
    let (Ok(dir), Ok(name)) = (
        std::env::var("KYUBI_N05_STORE"),
        std::env::var("KYUBI_N05_NAME"),
    ) else {
        return;
    };
    let store = SecretStore::open_pausing(std::path::Path::new(&dir), LIMIT, &|| {
        // Written to the pipe itself: the test harness captures `println!`.
        let mut out = std::io::stdout().lock();
        out.write_all(b"ABSENT\n").unwrap();
        out.flush().unwrap();
        let mut go = String::new();
        std::io::stdin().read_line(&mut go).unwrap();
    })
    .unwrap();
    store.put(&name, &format!("EXAMPLE-{name}")).unwrap();
}

#[test]
fn two_first_openers_make_one_key_and_both_secrets_open() {
    let dir = tempfile::tempdir().unwrap();
    let store_dir = dir.path().join("secrets");
    let mut children: Vec<_> = ["example_a", "example_b"]
        .iter()
        .map(|name| {
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    &*own_test!("child_opens_the_store_after_seeing_no_key"),
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env("KYUBI_N05_STORE", &store_dir)
                .env("KYUBI_N05_NAME", name)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    // Both have seen no key before either goes on.
    for child in &mut children {
        let mut lines = std::io::BufReader::new(child.stdout.as_mut().unwrap()).lines();
        assert!(
            // The harness writes "test <name> ... " before the test runs, without a newline.
            lines.any(|l| l.unwrap().ends_with("ABSENT")),
            "a child never reached the missing key"
        );
    }
    for child in &mut children {
        child.stdin.as_mut().unwrap().write_all(b"GO\n").unwrap();
    }
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    let store = SecretStore::open_existing(&store_dir, LIMIT).unwrap();
    for name in ["example_a", "example_b"] {
        let value = store
            .resolve(&format!("secret:{name}"), LIMIT)
            .unwrap_or_else(|e| panic!("{name} does not open: {e:?}"));
        assert_eq!(value.expose(), format!("EXAMPLE-{name}"));
    }
}

#[test]
fn a_key_file_that_is_not_a_key_is_refused_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    for left in [&b""[..], &b"EXAMPLE"[..]] {
        std::fs::write(dir.path().join("store.key"), left).unwrap();
        assert!(SecretStore::open(dir.path(), LIMIT).is_err());
        assert_eq!(std::fs::read(dir.path().join("store.key")).unwrap(), left);
    }
    // A creation cut short leaves only its own temporary file: the next opener makes the key.
    let fresh = tempfile::tempdir().unwrap();
    std::fs::write(fresh.path().join(".store.key.1.0.tmp"), b"EXAMPLE").unwrap();
    let store = SecretStore::open(fresh.path(), LIMIT).unwrap();
    store.put("example_c", "EXAMPLE-c").unwrap();
    assert_eq!(
        SecretStore::open(fresh.path(), LIMIT)
            .unwrap()
            .resolve("secret:example_c", LIMIT)
            .unwrap()
            .expose(),
        "EXAMPLE-c"
    );
}
