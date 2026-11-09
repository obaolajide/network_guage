# Read-only WinRT preflight using Windows PowerShell 5.1 and built-in assemblies.
param(
    [ValidateRange(1, 720)][int]$Hours = 24,
    [ValidateRange(1, 60)][int]$TimeoutSeconds = 20,
    [string]$OutputPath
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
[Windows.Networking.Connectivity.NetworkInformation,Windows.Networking.Connectivity,ContentType=WindowsRuntime] | Out-Null
[Windows.Networking.Connectivity.AttributedNetworkUsage,Windows.Networking.Connectivity,ContentType=WindowsRuntime] | Out-Null
[Windows.Networking.Connectivity.NetworkUsageStates,Windows.Networking.Connectivity,ContentType=WindowsRuntime] | Out-Null

function Await-Usage($Operation, [Type]$ResultType) {
    $method = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
        $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and
        $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
    } | Select-Object -First 1
    $task = $method.MakeGenericMethod($ResultType).Invoke($null, @($Operation))
    if (-not $task.Wait([TimeSpan]::FromSeconds($TimeoutSeconds))) {
        try { $Operation.Cancel() } catch {}
        throw "Windows usage query timed out after $TimeoutSeconds seconds"
    }
    $task.GetAwaiter().GetResult()
}

$end = [DateTimeOffset]::UtcNow
$begin = $end.AddHours(-$Hours)
$report = [ordered]@{
    schema_version = 1
    source = 'ConnectionProfile.GetAttributedNetworkUsageAsync'
    quality = 'OS-attributed; potentially delayed and partial'
    period_start_utc = $begin.ToString('o')
    period_end_utc = $end.ToString('o')
    queried_at_utc = [DateTimeOffset]::UtcNow.ToString('o')
    status = 'unavailable'
    profile_name = $null
    adapter_guid = $null
    records = @()
    error = $null
}
try {
    # Use the current Internet profile for a small preflight, not all saved networks.
    $profile = [Windows.Networking.Connectivity.NetworkInformation]::GetInternetConnectionProfile()
    if ($null -eq $profile) { throw 'Windows returned no current Internet connection profile' }
    $report.profile_name = $profile.ProfileName
    if ($null -ne $profile.NetworkAdapter) { $report.adapter_guid = $profile.NetworkAdapter.NetworkAdapterId.ToString() }
    $states = New-Object Windows.Networking.Connectivity.NetworkUsageStates
    $states.Roaming = [Windows.Networking.Connectivity.TriStates]::DoNotCare
    $states.Shared = [Windows.Networking.Connectivity.TriStates]::DoNotCare
    $operation = $profile.GetAttributedNetworkUsageAsync($begin, $end, $states)
    $records = @(Await-Usage $operation ([System.Collections.Generic.IReadOnlyList[Windows.Networking.Connectivity.AttributedNetworkUsage]]))
    $report.records = @($records | ForEach-Object {
        [ordered]@{
            attribution_id = $_.AttributionId
            attribution_name = $_.AttributionName
            bytes_received = [UInt64]$_.BytesReceived
            bytes_sent = [UInt64]$_.BytesSent
        }
    })
    $report.status = if ($records.Count -gt 0) { 'records-returned' } else { 'empty-not-proof-of-zero-usage' }
} catch {
    $report.error = $_.Exception.GetBaseException().Message
}
$json = $report | ConvertTo-Json -Depth 6
if ($OutputPath) {
    [System.IO.File]::WriteAllText($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputPath), $json, [System.Text.UTF8Encoding]::new($false))
} else {
    $json
}
if ($report.status -eq 'unavailable') { exit 1 }
