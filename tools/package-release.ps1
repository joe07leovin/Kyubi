param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Packages,
    [Parameter(Mandatory)][ValidateSet('windows-x64', 'linux-x64', 'linux-arm64', 'macos-arm64')][string]$Platform,
    [Parameter(Mandatory)][string]$Output,
    # The install profile the executable was built with; named in the archive when given.
    [ValidatePattern('^[a-z0-9-]*$')][string]$Profile = ''
)

$ErrorActionPreference = 'Stop'
$binary = (Resolve-Path -LiteralPath $Executable).Path
# The program must carry the screens of the commit being released (web/vite.config.ts writes the
# commit into every page); an old web/dist would ship old screens while every other check passes.
$release = if ($env:KYUBI_BUILD_ID) { $env:KYUBI_BUILD_ID } else { (git -C (Join-Path $PSScriptRoot '..') rev-parse HEAD).Trim() }
$embedded = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes($binary))
$mark = [regex]::Match($embedded, 'name="kyubi-build" content="([^"]*)"')
if (-not $mark.Success) { throw "$binary carries no screens built with a build marker; run npm --prefix web ci; npm --prefix web run build, then build kyubi again" }
if ($mark.Groups[1].Value -ne $release) { throw "$binary carries screens built from $($mark.Groups[1].Value), not $release; rebuild the web (npm --prefix web run build) and kyubi" }
$packages = (Resolve-Path -LiteralPath $Packages).Path
$packages_root = $packages
if (-not (Test-Path -LiteralPath (Join-Path $packages 'catalog.toml') -PathType Leaf)) {
    throw 'A pinned default package repository is required; no adapter is compiled into the collector'
}
$extension = if ($Platform -eq 'windows-x64') { 'zip' } else { 'tar.gz' }
$name = if ($Profile) { "kyubi-$Profile-$Platform.$extension" } else { "kyubi-$Platform.$extension" }
$destination = (New-Item -ItemType Directory -Path $Output -Force).FullName
$archive = Join-Path $destination $name
$staging = (New-Item -ItemType Directory -Path ([IO.Path]::Combine([IO.Path]::GetTempPath(), "kyubi-package-$([guid]::NewGuid())"))).FullName
$originalPath = $env:PATH
$originalConfigRoot = $env:XDG_CONFIG_HOME
try {
    $package = New-Item -ItemType Directory -Path (Join-Path $staging 'package')
    $install = New-Item -ItemType Directory -Path (Join-Path $staging 'install')
    Copy-Item -LiteralPath $binary -Destination $package.FullName
    Copy-Item -LiteralPath $packages -Destination (Join-Path $package.FullName 'adapters') -Recurse
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../docs/install.md') -Destination $package.FullName
    # Every data folder the program reads at run time, beside it (packaging/data-folders.toml):
    # deploy packs and starters, the schema packs and the rest of context/, the Ask provider files.
    # The first Python that really runs: on Windows `python3` can be the Microsoft Store stub.
    $python = $null
    foreach ($candidate in @('python3', 'python', 'py')) {
        if (Get-Command $candidate -ErrorAction SilentlyContinue) {
            # A stub writes to stderr, which $ErrorActionPreference = 'Stop' turns into an error.
            try {
                & $candidate -c 'import sys; sys.exit(0 if sys.version_info >= (3, 11) else 1)' 2>$null
                if ($LASTEXITCODE -eq 0) { $python = $candidate; break }
            } catch { continue }
        }
    }
    if (-not $python) { throw 'Python 3.11 or newer is needed to package the data folders' }
    & $python (Join-Path $PSScriptRoot 'data_folders.py') copy $package.FullName | Out-Null
    if ($LASTEXITCODE) { throw 'Could not copy the data folders beside the program' }
    if ($extension -eq 'zip') {
        Compress-Archive -Path (Join-Path $package.FullName '*') -DestinationPath $archive -Force
        Expand-Archive -LiteralPath $archive -DestinationPath $install.FullName
    } else {
        tar -czf $archive -C $package.FullName .
        if ($LASTEXITCODE) { throw 'Could not package Kyubi' }
        tar -xzf $archive -C $install.FullName
        if ($LASTEXITCODE) { throw 'Could not extract Kyubi package' }
    }

    $env:PATH = $install.FullName + [IO.Path]::PathSeparator + $originalPath
    $env:XDG_CONFIG_HOME = Join-Path $staging 'config'
    Push-Location $staging
    try {
        $installed = (Get-Command kyubi -CommandType Application | Select-Object -First 1).Source
        if ($installed -ne (Join-Path $install.FullName (Split-Path $binary -Leaf))) {
            throw "Smoke test resolved the wrong executable: $installed"
        }
        kyubi --version
        if ($LASTEXITCODE) { throw 'Packaged executable failed to start' }
        kyubi open --help
        if ($LASTEXITCODE) { throw 'Packaged executable did not expose the TUI entry point' }
        kyubi workspace current
        if ($LASTEXITCODE) { throw 'Packaged executable failed with an isolated user configuration' }
        $workspace = (New-Item -ItemType Directory -Path (Join-Path $staging 'workspace')).FullName
        $wal = (New-Item -ItemType Directory -Path (Join-Path $staging 'wal')).FullName
        $state = Join-Path $workspace 'state'
        $document = "[edge]`nid = `"package-smoke`"`nstate_dir = " + (ConvertTo-Json $state -Compress) + "`nlog_dir = " + (ConvertTo-Json $wal -Compress) + "`n"
        [IO.File]::WriteAllText((Join-Path $workspace 'channels.toml'), $document, (New-Object Text.UTF8Encoding($false)))
        kyubi workspace use $workspace
        if ($LASTEXITCODE) { throw 'Extracted distribution could not install its default package catalogue' }
        $registered = kyubi adapters list --json
        if ($LASTEXITCODE) { throw 'Extracted default packages failed integrity verification' }
        # Windows PowerShell 5.1 returns a JSON array as one object: enumerate it, as 7 does.
        # Not $packages: PowerShell names are case-insensitive, so that is the [string] parameter
        # $Packages, and assigning the list to it turns 24 packages into one string.
        $installed = @((($registered | Out-String) | ConvertFrom-Json) | ForEach-Object { $_ })
        if ($installed.Count -eq 0) { throw 'Release distribution must ship its default adapter packages' }
        # Every package of the catalogue (tools/package_adapters.py) is installed, none missing.
        $pinned = @(Select-String -LiteralPath (Join-Path $packages_root 'catalog.toml') -Pattern '^\[\[packages\]\]').Count
        if ($installed.Count -ne $pinned) { throw "Installed $($installed.Count) of the catalogue's $pinned adapter packages" }
        kyubi workspace use $workspace
        if ($LASTEXITCODE) { throw 'Default package registration is not idempotent' }
        # The set-up Form's Schema step: the installed program offers the schema packs shipped
        # beside it (a new site names no [context] folder).
        # Only a build with the screen has the Form (and the first-run command).
        kyubi first-run --help *> $null
        if (-not $LASTEXITCODE) {
            $schemas = @(kyubi --config (Join-Path $workspace 'channels.toml') first-run schemas)
            if ($LASTEXITCODE) { throw "The installed program offers no schema pack: $schemas" }
            if (-not ($schemas -match '^\s+isa95$')) { throw "The shipped isa95 schema pack is not offered: $schemas" }
        }
        if (@(Get-ChildItem -LiteralPath $wal -Force).Count -ne 0) { throw 'Package installation unexpectedly wrote to the WAL' }
    } finally {
        Pop-Location
    }
    $hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $name" | Set-Content -LiteralPath "$archive.sha256" -Encoding ascii
} finally {
    $env:PATH = $originalPath
    $env:XDG_CONFIG_HOME = $originalConfigRoot
    if ($staging -and $staging.StartsWith([IO.Path]::Combine([IO.Path]::GetTempPath(), 'kyubi-package-'))) {
        Remove-Item -LiteralPath $staging -Recurse -Force
    }
}
