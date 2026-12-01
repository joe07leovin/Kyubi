[CmdletBinding()]
param(
    [ValidateSet('linux/amd64', 'linux/arm64')]
    [string]$Platform = 'linux/amd64',
    [ValidateSet('Certificates', 'Configuration', 'Connections', 'Recovery', 'Publishing', 'PublishingTransport', 'BusinessInputs', 'Supervision', 'WalReads', 'PublishingBatch', 'IngressProfile', 'IngressOwner', 'SharedSdk', 'GatewayInputs', 'WriteOwner', 'TuiVisual')]
    [string]$Suite = 'Certificates'
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'native-log.ps1')
$repo = Split-Path $PSScriptRoot -Parent
$snapshot = Join-Path ([IO.Path]::GetTempPath()) ('kyubi-linux-check-' + [guid]::NewGuid())
$architecture = $Platform.Split('/')[1]
$image = "kyubi-certificate-check:$architecture"
$container = 'kyubi-certificate-check-' + [guid]::NewGuid().ToString('N')
$log = Join-Path ([IO.Path]::GetTempPath()) ($container + '.log')
$version = [regex]::Match((Get-Content (Join-Path $repo 'rust-toolchain.toml') -Raw), 'channel\s*=\s*"([0-9.]+)"').Groups[1].Value
if (!$version) { throw 'Expected an exact Rust version in rust-toolchain.toml' }

try {
    New-Item -ItemType Directory -Path $snapshot | Out-Null
    # Include working edits to tracked files; exclude .git, demo data and untracked secrets.
    $files = & git -C $repo -c core.quotepath=false ls-files
    if ($LASTEXITCODE -ne 0) { throw 'Cannot enumerate tracked source' }
    $untrackedSource = & git -C $repo ls-files --others --exclude-standard -- crates config connectors ontology Cargo.toml Cargo.lock
    if ($LASTEXITCODE -ne 0 -or $untrackedSource) { throw 'Track new source files before testing; this runner snapshots tracked files only' }
    foreach ($file in $files) {
        $source = Join-Path $repo $file
        if (!(Test-Path -LiteralPath $source -PathType Leaf)) { continue }
        $destination = Join-Path $snapshot $file
        New-Item -ItemType Directory -Force -Path (Split-Path $destination) | Out-Null
        Copy-Item -LiteralPath $source -Destination $destination
        # Snapshots share /workspace and target caches; older preserved mtimes
        # can make Cargo reuse an artifact built from different source bytes.
        (Get-Item -LiteralPath $destination).LastWriteTimeUtc = [DateTime]::UtcNow
    }
    Write-Host "Building $Platform test image with Rust $version. Log: $log"
    Write-Host ('Source: ' + (& git -C $repo rev-parse HEAD) + '; includes working edits to tracked files')
    $buildExit = Invoke-LoggedNative -Executable 'docker' -Arguments @('build', '--platform', $Platform, '--build-arg', "RUST_VERSION=$version", '-t', $image, (Join-Path $PSScriptRoot 'platform-check')) -Log $log
    if ($buildExit -ne 0) { throw "Linux test image build failed; see $log" }
    # Named caches are Linux-only and separated by architecture. No host Docker socket.
    # WAL fixtures must use the volume's real filesystem, not container overlay.
    # libtest --exact still exits zero for no matches: require the listed test first.
    $checks = 'mkdir -p /build/test-tmp; export TMPDIR=/build/test-tmp; id; uname -sm; rustc --version; cargo fmt --all --check; cargo_exact() { name="$1"; shift; listing=$(cargo test "$@" "$name" -- --list --exact) || return; printf "%s\n" "$listing" | grep -Fx -- "$name: test" > /dev/null || { echo "Missing exact test: $name" >&2; return 1; }; cargo test "$@" "$name" -- --exact; }; '
    if ($Suite -eq 'TuiVisual') {
        $checks += 'cargo clippy --locked -p kyubi-fs --all-targets -- -D warnings; cargo test --locked -p kyubi-fs --test main -- volume::'
    } elseif ($Suite -eq 'Connections') {
        $checks += 'cargo clippy --locked -p kyubi-core -p kyubi-connectors -p kyubi-tui -p kyubi-base -p kyubi-bin --all-targets -- -D warnings; cargo test --locked -p kyubi-base --lib cert::tests; cargo test --locked -p kyubi-base --lib cli::tests::cert_create_takes_a_device_days_and_replace; cargo test --locked -p kyubi-base --lib workspace::ui::package_setup_tests; cargo test --locked -p kyubi-base --lib workspace::catalog::tests; cargo test --locked -p kyubi-tui --test main -- connection_setup:: workspace_screens::; cargo test --locked -p kyubi-connectors --test main -- setup_browse:: opcua_config:: certificate_subject:: sdk_limits::; cargo test --locked -p kyubi-connectors --lib captured_sdk_policy'
    } elseif ($Suite -eq 'WriteOwner') {
        $checks += 'cargo clippy --locked -p kyubi-core -p kyubi-config -p kyubi-opcua-common -p kyubi-opcua-write -p kyubi-base -p kyubi-bin -p kyubi-gateway --all-targets -- -D warnings; cargo clippy --locked -p kyubi-opcua-common --no-default-features --all-targets -- -D warnings; cargo test --locked -p kyubi-opcua-common --features native-sdk --lib; cargo test --locked -p kyubi-opcua-write --lib; cargo test --locked -p kyubi-gateway --bin kyubi-gateway; cargo test --locked -p kyubi-gateway --test main -- configuration_input::; cargo test --locked -p kyubi-gateway --test fixture_package; cargo test --locked -p kyubi-base --lib mapping_commit::tests; cargo test --locked -p kyubi-base --lib mapping_bundle::tests; cargo test --locked -p kyubi-base --lib workspace::catalog::tests; cargo_exact run_reload::tests::restart_bound_component_policy_refuses_activation_and_preserves_the_old_snapshot --locked -p kyubi-base --lib; cargo test --locked -p kyubi-base --lib business_preview; cargo_exact workspace_cli::ingress_component_file_uses_shared_review_reopen_and_stale_protection --locked -p kyubi-bin --test main; cargo test --locked -p kyubi-connectors --test main -- sdk_limits:: read_only_session::; cargo test --locked -p kyubi-tui --test main -- workspace_screens:: connection_setup::'
    } elseif ($Suite -eq 'GatewayInputs') {
        $checks += 'cargo clippy --locked -p kyubi-config -p kyubi-base -p kyubi-bin -p kyubi-gateway --all-targets -- -D warnings; cargo test --locked -p kyubi-config --lib input::tests; cargo test --locked -p kyubi-config --test main -- setup:: document:: repository::; cargo test --locked -p kyubi-gateway --bin kyubi-gateway; cargo test --locked -p kyubi-gateway --test main -- configuration_input::; cargo test --locked -p kyubi-gateway --test fixture_package; cargo test --locked -p kyubi-base --lib run_business::tests; cargo_exact workspace_cli::ingress_component_file_uses_shared_review_reopen_and_stale_protection --locked -p kyubi-bin --test main'
    } elseif ($Suite -eq 'SharedSdk') {
        $checks += 'cargo clippy --locked -p kyubi-opcua-common --no-default-features --all-targets -- -D warnings; cargo clippy --locked -p kyubi-opcua-common -p kyubi-connectors -p kyubi-opcua-write --all-targets -- -D warnings; cargo test --locked -p kyubi-opcua-common --features native-sdk; cargo test --locked -p kyubi-connectors --test main -- sdk_limits:: read_only_session::; cargo test --locked -p kyubi-connectors --lib captured_sdk_policy; cargo test --locked -p kyubi-opcua-write --lib'
    } elseif ($Suite -eq 'IngressOwner') {
        $checks += 'cargo clippy --locked -p kyubi-core -p kyubi-ingest-json -p kyubi-mqtt -p kyubi-tui -p kyubi-base -p kyubi-bin --all-targets -- -D warnings; cargo test --locked -p kyubi-ingest-json --lib; cargo test --locked -p kyubi-ingest-json --test main -- contract:: delivery:: receipt::; cargo test --locked -p kyubi-base --lib run_business::tests; cargo_exact run_reload::tests::restart_bound_component_policy_refuses_activation_and_preserves_the_old_snapshot --locked -p kyubi-base --lib; cargo test --locked -p kyubi-base --lib activation_diagnostic_names_the_owned_restart_condition_without_echoing_parser_input; cargo_exact connection_setup::typed_defaults_choices_and_references_use_the_common_configure_form --locked -p kyubi-tui --test main; cargo_exact workspace_cli::ingress_component_file_uses_shared_review_reopen_and_stale_protection --locked -p kyubi-bin --test main; cargo test --locked -p kyubi-tui --test main -- workspace_screens:: connection_setup::; cargo test --locked -p kyubi-mqtt --lib settings::tests'
    } elseif ($Suite -eq 'IngressProfile') {
        $checks += 'cargo clippy --locked -p kyubi-base -p kyubi-bin --all-targets -- -D warnings; cargo test --locked -p kyubi-base --lib run_business::tests; cargo test --locked -p kyubi-base --lib settings::tests'
    } elseif ($Suite -eq 'PublishingBatch') {
        $checks += 'cargo clippy --locked -p kyubi-core -p kyubi-mqtt -p kyubi-base -p kyubi-bin --all-targets -- -D warnings; cargo test --locked -p kyubi-mqtt --lib; cargo test --locked -p kyubi-mqtt --test main -- kokonoe_birth:: kokonoe_position:: kokonoe_gaps:: kokonoe_sparkplug::; cargo_exact run_reload::tests::restart_bound_component_policy_refuses_activation_and_preserves_the_old_snapshot --locked -p kyubi-base --lib; cargo_exact settings::tests::historical_tuning_retains_custom_values_and_new_batch_has_strict_form_validation --locked -p kyubi-mqtt --lib; cargo_exact workspace_cli::ingress_component_file_uses_shared_review_reopen_and_stale_protection --locked -p kyubi-bin --test main'
    } elseif ($Suite -eq 'WalReads') {
        $checks += 'cargo clippy --locked -p kyubi-wal --all-targets -- -D warnings; cargo test --locked -p kyubi-wal --lib; cargo test --locked -p kyubi-wal --test main -- reader:: open:: known_answer:: writer::'
    } elseif ($Suite -eq 'Supervision') {
        $checks += 'cargo clippy --locked -p kyubi-core -p kyubi-config -p kyubi-tui -p kyubi-base -p kyubi-bin --all-targets -- -D warnings; cargo test --locked -p kyubi-config --lib; cargo test --locked -p kyubi-config --test main -- document:: repository::; cargo test --locked -p kyubi-base --lib run_sources::tests; cargo test --locked -p kyubi-base --lib source_handover; cargo test --locked -p kyubi-base --lib settings::tests; cargo_exact run_sources::tests::captured_supervision_bounds_queue_and_observes_readiness_cadence --locked -p kyubi-base --lib; cargo test --locked -p kyubi-tui --lib settings_screen::tests'
    } elseif ($Suite -eq 'BusinessInputs') {
        $checks += 'cargo clippy --locked -p kyubi-config -p kyubi-base -p kyubi-bin --all-targets -- -D warnings; cargo test --locked -p kyubi-config --lib input::tests; cargo test --locked -p kyubi-base --lib business_preview; cargo test --locked -p kyubi-base --lib parser_diagnostics_never_retain_submitted_source_or_values'
    } elseif ($Suite -eq 'PublishingTransport') {
        $checks += 'cargo clippy --locked -p kyubi-mqtt --all-targets -- -D warnings; cargo test --locked -p kyubi-mqtt --lib; cargo test --locked -p kyubi-mqtt --test main -- kokonoe_birth:: kokonoe_position:: kokonoe_gaps:: kokonoe_sparkplug::'
    } elseif ($Suite -eq 'Publishing') {
        $checks += 'cargo clippy --locked -p kyubi-core -p kyubi-config -p kyubi-tui -p kyubi-mqtt -p kyubi-base -p kyubi-bin --all-targets -- -D warnings; cargo test --locked -p kyubi-core --lib settings_value_tests; cargo test --locked -p kyubi-config --test main -- setup::; cargo test --locked -p kyubi-mqtt --lib; cargo test --locked -p kyubi-mqtt --test main -- kokonoe_birth:: kokonoe_position:: kokonoe_gaps:: kokonoe_sparkplug::; cargo test --locked -p kyubi-base --lib workspace::; cargo test --locked -p kyubi-bin --test main -- workspace_cli::; cargo test --locked -p kyubi-tui --test main -- connection_setup:: workspace_screens::'
    } elseif ($Suite -eq 'Recovery') {
        $checks += 'cargo clippy --locked -p kyubi-connectors -p kyubi-base -p kyubi-bin --all-targets -- -D warnings; cargo test --locked -p kyubi-base --lib run_backfill::tests; cargo test --locked -p kyubi-base --lib workspace::ui::package_setup_tests; cargo test --locked -p kyubi-connectors --lib opcua::backfill::tests; cargo test --locked -p kyubi-connectors --lib opcua::read_limits::tests; cargo test --locked -p kyubi-connectors --lib opcua::source::tests; cargo test --locked -p kyubi-connectors --test main -- setup_browse:: opcua_config:: certificate_subject::'
    } else {
        $packages = if ($Suite -eq 'Configuration') { '-p kyubi-config -p kyubi-tui' } else { '-p kyubi-fs -p kyubi-security -p kyubi-ingest-json' }
        $checks += "cargo clippy --locked $packages --all-targets -- -D warnings; cargo test --locked $packages"
    }
    $run = @('run', '--rm', '--name', $container, '--platform', $Platform,
        '--mount', "type=bind,source=$snapshot,target=/workspace,readonly",
        '--mount', "type=volume,source=kyubi-check-$architecture-target,target=/build",
        '--mount', "type=volume,source=kyubi-check-$architecture-registry,target=/cargo/registry",
        $image, 'sh', '-ec',
        "chown -R kyubi-check:kyubi-check /build /cargo; exec runuser -u kyubi-check -- sh -ec '$checks'")
    Write-Host "Running scoped Linux checks. Log: $log"
    $runExit = Invoke-LoggedNative -Executable 'docker' -Arguments $run -Log $log -Append
    if ($runExit -ne 0) { throw "Linux checks failed; see $log" }
    Write-Host "PASS: $Platform $Suite checks. Log: $log"
} finally {
    # Remove only our disposable source snapshot, after checking its resolved location.
    $resolved = [IO.Path]::GetFullPath($snapshot)
    $tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\', '/') + [IO.Path]::DirectorySeparatorChar
    if ($resolved.StartsWith($tempRoot, [StringComparison]::OrdinalIgnoreCase) -and
        (Split-Path $resolved -Leaf).StartsWith('kyubi-linux-check-') -and
        (Test-Path -LiteralPath $resolved)) {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
