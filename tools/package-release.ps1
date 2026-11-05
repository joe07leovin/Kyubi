param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][ValidateSet('windows-x64', 'linux-x64', 'linux-arm64', 'macos-arm64')][string]$Platform,
    [Parameter(Mandatory)][string]$Output
)

$ErrorActionPreference = 'Stop'
$binary = (Resolve-Path -LiteralPath $Executable).Path
$extension = if ($Platform -eq 'windows-x64') { 'zip' } else { 'tar.gz' }
$name = "kyubi-$Platform.$extension"
$destination = (New-Item -ItemType Directory -Path $Output -Force).FullName
$archive = Join-Path $destination $name
$staging = (New-Item -ItemType Directory -Path ([IO.Path]::Combine([IO.Path]::GetTempPath(), "kyubi-package-$([guid]::NewGuid())"))).FullName
$originalPath = $env:PATH
$originalConfigRoot = $env:XDG_CONFIG_HOME
try {
    $package = New-Item -ItemType Directory -Path (Join-Path $staging 'package')
    $install = New-Item -ItemType Directory -Path (Join-Path $staging 'install')
    Copy-Item -LiteralPath $binary -Destination $package.FullName
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../docs/install.md') -Destination $package.FullName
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
