[CmdletBinding()]
param([Parameter(Mandatory = $true)][string]$Python)
$ErrorActionPreference = 'Stop'
. (Join-Path (Split-Path $PSScriptRoot -Parent) 'native-log.ps1')
$fixture = Join-Path ([IO.Path]::GetTempPath()) ('kyubi-native-log-' + [guid]::NewGuid())
try {
    New-Item -ItemType Directory -Path $fixture | Out-Null
    $program = Join-Path $fixture 'native fixture.py'
    @'
import sys
print("stdout:" + sys.argv[1])
print("native-progress", file=sys.stderr)
print("", file=sys.stderr)
sys.exit(int(sys.argv[2]))
'@ | Set-Content -LiteralPath $program -Encoding utf8
    $log = Join-Path $fixture 'native output.log'
    foreach ($code in @(0, 7)) {
        $actual = Invoke-LoggedNative -Executable $Python -Arguments @($program, 'argument with spaces', "$code") -Log $log -Append:($code -ne 0)
        if ($actual -ne $code) { throw "Wrong native exit: $actual" }
        if ($ErrorActionPreference -ne 'Stop') { throw 'Caller error preference changed' }
    }
    $text = Get-Content -LiteralPath $log -Raw
    if ($text.Contains('System.Management.Automation.RemoteException')) { throw 'Blank stderr rendered as a fake exception' }
    if ([regex]::Matches($text, 'stdout:argument with spaces').Count -ne 2 -or
        [regex]::Matches($text, 'native-progress').Count -ne 2) { throw 'Missing output or append/argument failure' }
    foreach ($case in @('missing executable', 'unwritable log')) {
        $failed = $false
        try {
            if ($case -eq 'missing executable') {
                Invoke-LoggedNative -Executable (Join-Path $fixture 'absent.exe') -Log $log | Out-Null
            } else {
                Invoke-LoggedNative -Executable $Python -Arguments @($program, 'value', '0') -Log $fixture | Out-Null
            }
        } catch { $failed = $true }
        if (!$failed -or $ErrorActionPreference -ne 'Stop') { throw "Unsafe $case behavior" }
    }
    Write-Host "PASS: PowerShell $($PSVersionTable.PSVersion) native logging regression"
} finally {
    $resolved = [IO.Path]::GetFullPath($fixture)
    $tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\', '/') + [IO.Path]::DirectorySeparatorChar
    if ($resolved.StartsWith($tempRoot, [StringComparison]::OrdinalIgnoreCase) -and
        (Split-Path $resolved -Leaf).StartsWith('kyubi-native-log-') -and
        (Test-Path -LiteralPath $resolved)) { Remove-Item -LiteralPath $resolved -Recurse -Force }
}
