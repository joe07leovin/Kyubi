use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(serde::Serialize)]
struct Manifest {
    artifact: String,
    sha256: String,
    bytes: u64,
}

fn manifest(artifact: String, sha256: String, bytes: u64) -> Result<Manifest, String> {
    Ok(Manifest {
        artifact,
        sha256,
        bytes,
    })
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

static SERVED: AtomicUsize = AtomicUsize::new(0);

#[test]
fn the_manifest_flag_prints_the_manifest_and_serves_nothing() {
    let mut out = Vec::new();
    let package = Package {
        manifest,
        runtime: Runtime::Threads(|| Err("no policy".into())),
        stop: Stop::Withheld("Template stopped"),
        serve: |_| async {
            SERVED.fetch_add(1, Ordering::SeqCst);
            Ok(())
        },
    };
    run(
        package,
        args(&["--package-manifest", "a.exe", "abc", "12"]),
        &mut out,
    )
    .unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "artifact = \"a.exe\"\nsha256 = \"abc\"\nbytes = 12\n"
    );
    assert_eq!(SERVED.load(Ordering::SeqCst), 0);
}

#[test]
fn wrong_manifest_arguments_are_refused() {
    for wrong in [
        args(&["--package-manifest", "a.exe", "abc"]),
        args(&["--package-manifest", "a.exe", "abc", "12", "more"]),
        args(&["--package-manifest", "a.exe", "abc", "twelve"]),
    ] {
        let package = Package {
            manifest,
            runtime: Runtime::CurrentThread,
            stop: Stop::Withheld("stopped"),
            serve: |_| async { Ok(()) },
        };
        let refused = run(package, wrong, &mut Vec::new()).unwrap_err();
        // The words the packages that show the cause have always used.
        assert!(
            refused == "Expected artifact, fingerprint and length" || refused == "Invalid length",
            "{refused}"
        );
    }
}

#[test]
fn the_package_serves_with_its_arguments_on_the_runtime_it_names() {
    for runtime in [
        Runtime::CurrentThread,
        Runtime::MultiThread,
        Runtime::Threads(|| Ok(2)),
    ] {
        let package = Package {
            manifest,
            runtime,
            stop: Stop::Said(None),
            serve: |given: Vec<String>| async move {
                assert_eq!(given, ["--config", "x"]);
                Err("stopped by the test".to_owned())
            },
        };
        assert_eq!(
            run(package, args(&["--config", "x"]), &mut Vec::new()),
            Err("stopped by the test".to_owned())
        );
    }
}

#[test]
fn a_policy_that_cannot_be_read_stops_the_package_before_it_serves() {
    let package = Package {
        manifest,
        runtime: Runtime::Threads(|| Err("policy unreadable".into())),
        stop: Stop::Withheld("stopped"),
        serve: |_| async { panic!("served without a policy") },
    };
    assert_eq!(
        run(package, Vec::new(), &mut Vec::new()),
        Err("policy unreadable".to_owned())
    );
}

#[test]
fn the_stop_line_withholds_or_says_the_cause() {
    assert_eq!(
        stop_line(
            Stop::Withheld("Source stopped; inspect the fixed package outcome"),
            "secret"
        ),
        "Source stopped; inspect the fixed package outcome"
    );
    assert_eq!(
        stop_line(Stop::Said(Some("OPC UA write driver stopped")), "no route"),
        "OPC UA write driver stopped: no route"
    );
    assert_eq!(stop_line(Stop::Said(None), "no route"), "no route");
}

#[test]
fn a_one_shot_package_serves_in_place_and_prints_its_manifest() {
    let mut out = Vec::new();
    let package = Package {
        manifest,
        runtime: Runtime::CurrentThread,
        stop: Stop::Said(None),
        serve: |given: Vec<String>| {
            assert_eq!(given, ["--scan"]);
            Err("Unexpected package arguments".to_owned())
        },
    };
    assert_eq!(
        run_blocking(package, args(&["--scan"]), &mut Vec::new()),
        Err("Unexpected package arguments".to_owned())
    );
    let package = Package {
        manifest,
        runtime: Runtime::CurrentThread,
        stop: Stop::Said(None),
        serve: |_: Vec<String>| -> Result<(), String> { panic!("served for a manifest") },
    };
    run_blocking(
        package,
        args(&["--package-manifest", "a.exe", "abc", "12"]),
        &mut out,
    )
    .unwrap();
    assert!(
        String::from_utf8(out)
            .unwrap()
            .starts_with("artifact = \"a.exe\"")
    );
}
