# Native stderr is diagnostic text, not a PowerShell terminating error. Callers
# still decide success from the returned process exit code; log I/O must fail.
function Invoke-LoggedNative {
    param(
        [Parameter(Mandatory = $true)][string]$Executable,
        [string[]]$Arguments = @(),
        [Parameter(Mandatory = $true)][string]$Log,
        [switch]$Append
    )
    # Function scope restores the caller's preference, including on exceptions.
    $ErrorActionPreference = 'Continue'
    $global:LASTEXITCODE = $null
    & $Executable @Arguments 2>&1 |
        ForEach-Object {
            if ($_ -is [System.Management.Automation.ErrorRecord]) { $_.Exception.Message }
            else { $_.ToString() }
        } |
        Out-File -LiteralPath $Log -Append:$Append -Encoding utf8 -ErrorAction Stop
    if ($null -eq $global:LASTEXITCODE) { throw "Native command did not start; see $Log" }
    return $global:LASTEXITCODE
}
