<#
.SYNOPSIS
Samples one Windows process for DurationSeconds after warmup.
.EXAMPLE
.\scripts\perf\stability.ps1 -Program .\target\release\apus.exe -ArgumentList @('run-js', 'app.js', '--backend', 'software') -WarmupSeconds 30 -DurationSeconds 3600 -IntervalSeconds 5 -OutputPath stability.json
.DESCRIPTION
Run from the desired working directory. Pass arguments as separate strings.
Child stdout is discarded to keep JSON clean. Stderr remains visible.
The script stops its child after sampling. Early exit produces a partial
report and a terminating error. With -UntilExit, require a zero exit before
the deadline and at least one post-warmup sample. Omit OutputPath for JSON on stdout.
#>
[CmdletBinding()]
param(
    [ValidateNotNullOrEmpty()][string]$Program = '.\target\release\apus.exe',
    [string[]]$ArgumentList = @(),
    [ValidateRange(0, 2147483)][int]$WarmupSeconds = 30,
    [ValidateRange(1, 2147483)][int]$DurationSeconds = 600,
    [ValidateRange(1, 2147483)][int]$IntervalSeconds = 5,
    [string]$OutputPath,
    [switch]$UntilExit
)

$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Windows is required.' }
if ($OutputPath) {
    $reportFile = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputPath)
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($reportFile))
}

# Windows PowerShell 5.1 lacks ProcessStartInfo.ArgumentList. Double
# backslashes before embedded quotes and before the closing quote.
$quoted = foreach ($arg in $ArgumentList) {
    '"' + (($arg -replace '(\\*)"', '$1$1\"') -replace '(\\+)$', '$1$1') + '"'
}
$start = [Diagnostics.ProcessStartInfo]::new()
$start.FileName = (Get-Command -Name $Program -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
$start.Arguments = $quoted -join ' '
$start.WorkingDirectory = $PWD.ProviderPath
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.RedirectStandardOutput = $true

function Get-Summary($values) {
    if ($null -eq $values) { return $null }
    $range = $values | Measure-Object -Minimum -Maximum
    [ordered]@{
        first = $values[0]; last = $values[-1]; delta = $values[-1] - $values[0]
        min = $range.Minimum; max = $range.Maximum
    }
}

$samples = [Collections.Generic.List[object]]::new()
$startedUtc = [DateTime]::UtcNow.ToString('o')
$child = [Diagnostics.Process]::Start($start)
try {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $childId = $child.Id
    $drain = $child.StandardOutput.BaseStream.CopyToAsync([IO.Stream]::Null)
    $due = 1000L * $WarmupSeconds
    $end = $due + 1000L * $DurationSeconds
    while ($true) {
        $wait = [Math]::Max(0L, $due - $clock.ElapsedMilliseconds)
        if ($child.WaitForExit([Math]::Min(500, [int]$wait))) { break }
        if ($clock.ElapsedMilliseconds -lt $due) { continue }
        $child.Refresh()
        $elapsed = $clock.ElapsedMilliseconds
        try {
            $sample = [ordered]@{
                elapsedMs = $elapsed
                privateBytes = $child.PrivateMemorySize64
                handles = $child.HandleCount
            }
        } catch {
            if ($child.HasExited) { break }
            throw
        }
        if ($child.HasExited) { break }
        $samples.Add([pscustomobject]$sample)
        if ($elapsed -ge $end) { break }
        $due = [Math]::Min($end, $due + 1000L * $IntervalSeconds)
    }
    $exitCode = $null
    if ($child.HasExited) { $exitCode = $child.ExitCode }
} finally {
    try {
        if (!$child.HasExited) {
            $child.Kill()
            $child.WaitForExit()
        }
    } finally { $child.Dispose() }
}

$completed = if ($UntilExit) { $exitCode -eq 0 -and $samples.Count -gt 0 } else { $null -eq $exitCode }
$json = [ordered]@{
    program = $start.FileName
    arguments = $ArgumentList
    pid = $childId
    startedUtc = $startedUtc
    warmupSeconds = $WarmupSeconds
    durationSeconds = $DurationSeconds
    intervalSeconds = $IntervalSeconds
    completed = $completed
    untilExit = [bool]$UntilExit
    exitCode = $exitCode
    sampleCount = $samples.Count
    privateBytes = Get-Summary $samples.privateBytes
    handles = Get-Summary $samples.handles
    samples = $samples
} | ConvertTo-Json -Depth 5
if ($OutputPath) {
    [IO.File]::WriteAllText($reportFile, $json, [Text.UTF8Encoding]::new($false))
} else { $json }
if (!$completed) { throw "Process $childId did not complete sampling successfully (exit=$exitCode, samples=$($samples.Count))." }
