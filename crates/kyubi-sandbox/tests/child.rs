//! The confined parser, end to end: this test program starts itself as the child. A parse
//! comes back; on Linux the child can reach no network, not even a listener on this machine,
//! and cannot take more memory than allowed; a slow child is stopped; one that answers too
//! much or fails is an error. (A harness-less test: run by `cargo test -p kyubi-sandbox`.)
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_sandbox::{CHILD_ARGUMENT, Error, Limits, child, run};

fn limits() -> Limits {
    Limits {
        memory_bytes: 512 * 1024 * 1024,
        timeout_ms: 5_000,
        output_bytes: 1024,
        ..Limits::shipped().unwrap()
    }
}

fn main() {
    // A test runner asks for the tests with `--list` (nextest, then again with `--ignored`):
    // this program is one test, `checks`, run by running it.
    if std::env::args().any(|a| a == "--list") {
        if !std::env::args().any(|a| a == "--ignored") {
            println!("checks: test");
        }
        return;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some(CHILD_ARGUMENT) {
        let task = args.get(1).cloned().unwrap_or_default();
        std::process::exit(child(limits(), |input| match task.as_str() {
            "upper" => Ok(input.to_ascii_uppercase()),
            "network" => {
                let address = std::str::from_utf8(input).unwrap().trim().to_owned();
                match std::net::TcpStream::connect(address) {
                    Ok(_) => Ok(b"connected".to_vec()),
                    Err(e) => Err(format!("no network: {}", e.kind())),
                }
            }
            "memory" => {
                let mut hog: Vec<Vec<u8>> = Vec::new();
                for _ in 0..64 {
                    let mut block = Vec::<u8>::new();
                    block
                        .try_reserve_exact(64 * 1024 * 1024)
                        .map_err(|_| "memory refused".to_owned())?;
                    hog.push(block);
                }
                Ok(format!("took {} blocks", hog.len()).into_bytes())
            }
            "slow" => {
                std::thread::sleep(std::time::Duration::from_secs(30));
                Ok(vec![])
            }
            "loud" => Ok(vec![b'x'; 4096]),
            _ => Err("no such task".into()),
        }));
    }
    let me = std::env::current_exe().unwrap();
    // A parse comes back, with only what the child wrote.
    assert_eq!(run(&me, "upper", b"pump", limits()).unwrap(), b"PUMP");
    // Bounds the parent keeps whatever the system.
    assert_eq!(
        run(
            &me,
            "upper",
            &[0; 2048],
            Limits {
                input_bytes: 1024,
                ..limits()
            }
        ),
        Err(Error::TooLarge(1024))
    );
    assert_eq!(run(&me, "loud", b"", limits()), Err(Error::TooMuch(1024)));
    assert_eq!(
        run(
            &me,
            "slow",
            b"",
            Limits {
                timeout_ms: 300,
                ..limits()
            }
        ),
        Err(Error::Timeout(300))
    );
    assert!(
        matches!(run(&me, "nothing", b"", limits()), Err(Error::Refused(r)) if r == "no such task")
    );
    if kyubi_sandbox::confined() {
        // Even a listener on this machine cannot be reached from the child.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let said = run(&me, "network", address.as_bytes(), limits());
        assert_eq!(
            said,
            Err(Error::Refused("no network: permission denied".into())),
            "{said:?}"
        );
        // The parent itself still can: the filter is the child's alone.
        std::net::TcpStream::connect(&address).unwrap();
        // More memory than allowed is refused inside the child.
        let said = run(&me, "memory", b"", limits());
        assert_eq!(
            said,
            Err(Error::Refused("memory refused".into())),
            "{said:?}"
        );
    } else {
        eprintln!(
            "this system does not confine a parser's network; only the parent's bounds were checked"
        );
    }
    println!("sandbox: all checks passed");
}
