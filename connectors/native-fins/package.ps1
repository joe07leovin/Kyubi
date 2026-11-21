param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Output,
    [switch]$DistributionDefault
)

# Packaging is explicit local build tooling. It never installs, contacts a PLC,
# creates credentials, or changes an existing package directory.
$ErrorActionPreference = 'Stop'
$binary = Get-Item -LiteralPath (Resolve-Path -LiteralPath $Executable).Path
if ($binary.PSIsContainer) { throw 'Provide the built native adapter executable' }
$destination = [IO.Path]::GetFullPath($Output)
if (Test-Path -LiteralPath $destination) { throw 'Package output must be a new directory' }
if ($DistributionDefault) {
    $catalog = Join-Path ([IO.Path]::GetDirectoryName($destination)) 'catalog.toml'
    if (Test-Path -LiteralPath $catalog) { throw 'Default catalogue already exists; review its existing packages separately' }
    $leaf = [IO.Path]::GetFileName($destination)
    if ($leaf -notmatch '^[A-Za-z0-9_-]+$') { throw 'Use a portable directory name for a bundled package' }
}
# This packaging format uses one portable artifact basename; the platform suffix
# is preserved without passing a user-controlled filename into argument syntax.
$artifact = 'source-adapter' + $binary.Extension
if ($artifact -notmatch '^source-adapter(\.[A-Za-z0-9_-]+)?$') { throw 'Unsupported artifact suffix' }
$hasher = [Security.Cryptography.SHA256]::Create()
$inputStream = [IO.File]::OpenRead($binary.FullName)
try {
    $hash = [BitConverter]::ToString($hasher.ComputeHash($inputStream)).Replace('-', '').ToLowerInvariant()
} finally {
    $inputStream.Dispose()
    $hasher.Dispose()
}
$start = New-Object Diagnostics.ProcessStartInfo
$start.FileName = $binary.FullName
$start.Arguments = "--package-manifest $artifact $hash $($binary.Length)"
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
$start.StandardOutputEncoding = New-Object Text.UTF8Encoding($false)
$process = New-Object Diagnostics.Process
$process.StartInfo = $start
try {
    if (-not $process.Start()) { throw 'Native package metadata emission did not start' }
    $metadata = $process.StandardOutput.ReadToEndAsync()
    $errors = $process.StandardError.ReadToEndAsync()
    $process.WaitForExit()
    if ($process.ExitCode -ne 0) { throw 'Native package metadata emission failed' }
    $text = $metadata.GetAwaiter().GetResult()
    $null = $errors.GetAwaiter().GetResult()
} finally { $process.Dispose() }
$null = New-Item -ItemType Directory -Path $destination
Copy-Item -LiteralPath $binary.FullName -Destination (Join-Path $destination $artifact)
[IO.File]::WriteAllText((Join-Path $destination 'adapter.toml'), $text, (New-Object Text.UTF8Encoding($false)))
# The package's card (picture and tags for the screens), packed as one more reviewed document.
$card = Join-Path $PSScriptRoot 'card.toml'
if (Test-Path -LiteralPath $card) {
    & python (Join-Path $PSScriptRoot '..\..\tools\package_card.py') $destination $card
    if ($LASTEXITCODE) { throw 'Could not pack the card' }
}
if ($DistributionDefault) {
    $hasher = [Security.Cryptography.SHA256]::Create()
    try {
        $digest = [BitConverter]::ToString($hasher.ComputeHash([Text.Encoding]::UTF8.GetBytes($text))).Replace('-', '').ToLowerInvariant()
    } finally { $hasher.Dispose() }
    $contents = "version = 1`n`n[[packages]]`ndirectory = `"$leaf`"`ndigest = `"$digest`"`n"
    $file = [IO.File]::Open($catalog, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
    try {
        $bytes = [Text.Encoding]::UTF8.GetBytes($contents)
        $file.Write($bytes, 0, $bytes.Length)
        $file.Flush($true)
    } finally { $file.Dispose() }
}
Write-Output "Created native package: $destination"
Write-Output 'Exact artifact bytes still require repository review and explicit installation.'
