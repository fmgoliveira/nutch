<#
.SYNOPSIS
Measures Nutch against the budgets in docs/ARCHITECTURE.md#budgets.

.DESCRIPTION
Starts nutch.exe, waits, then samples memory and CPU every second. Prints
min/avg/max and writes every sample to perf/<mode>-<timestamp>.csv.

CPU is "\Process(nutch)\% Processor Time" divided by the logical core count.

The machine is kept awake while measuring. If it sleeps anyway (lid, power
button), the run fails instead of reporting numbers from a suspended process.

-Animate morphs the island the whole time through the debug named pipe, which
only debug builds have, so it defaults to target\debug\nutch.exe.

.EXAMPLE
cargo build --release -p nutch; tools\perf.ps1

.EXAMPLE
cargo build -p nutch; tools\perf.ps1 -Animate -Minutes 5
#>
param(
    [string]$Exe,
    [string]$Config,
    [double]$Minutes = 10,
    [int]$WarmupSeconds = 30,
    [switch]$Animate,
    # Label used in the CSV file name.
    [string]$Name
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if (-not $Exe) {
    $profileDir = if ($Animate) { 'debug' } else { 'release' }
    $Exe = Join-Path $root "target\$profileDir\nutch.exe"
}
if (-not $Config) { $Config = Join-Path $root 'docs\examples\config.yaml' }
if (-not $Name) { $Name = if ($Animate) { 'animate' } else { 'idle' } }
if (-not (Test-Path $Exe)) { throw "No executable at $Exe. Build it first." }
if (Get-Process nutch -ErrorAction SilentlyContinue) {
    throw 'nutch is already running. Stop it so only the measured process is counted.'
}

$cores = [Environment]::ProcessorCount
$out = Join-Path $root 'perf'
New-Item -ItemType Directory -Force $out | Out-Null
$csv = Join-Path $out ("{0}-{1:yyyyMMdd-HHmmss}.csv" -f $Name, (Get-Date))

# ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED, until cleared below.
$power = Add-Type -Namespace Perf -Name Power -PassThru -MemberDefinition '[DllImport("kernel32.dll")] public static extern uint SetThreadExecutionState(uint flags);'
[void]$power::SetThreadExecutionState([uint32]'0x80000003')

$process = Start-Process $Exe -ArgumentList '--config', "`"$Config`"" -PassThru
$pipe = $null
$morpher = $null
try {
    Write-Host "Warming up for $WarmupSeconds s..."
    Start-Sleep -Seconds $WarmupSeconds

    if ($Animate) {
        # Connecting here fails loudly for a build without the pipe.
        $pipe = [System.IO.Pipes.NamedPipeClientStream]::new('.', 'nutch-debug', 'Out')
        try { $pipe.Connect(5000) }
        catch { throw 'Cannot open the debug pipe. Is this a debug build?' }
        # A separate thread keeps morphing while this one samples.
        $morpher = Start-ThreadJob {
            $writer = [System.IO.StreamWriter]::new($using:pipe)
            $writer.AutoFlush = $true
            $keys = 'f3', 'f1', 'f2', 'f1'
            for ($i = 0; ; $i++) {
                $writer.WriteLine($keys[$i % $keys.Count])
                Start-Sleep -Milliseconds 600
            }
        }
    }

    $counter = [System.Diagnostics.PerformanceCounter]::new('Process', '% Processor Time', 'nutch', $true)
    # The first reading of a rate counter is always zero.
    [void]$counter.NextValue()
    $count = [int]($Minutes * 60)
    Write-Host "Sampling $count times, once a second, on $cores logical cores..."
    $samples = [System.Collections.Generic.List[object]]::new()
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    $previous = Get-Date
    for ($i = 1; $i -le $count; $i++) {
        # Sleeping to the next whole second keeps the cadence from drifting.
        $wait = $i * 1000 - $clock.ElapsedMilliseconds
        if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }
        $now = Get-Date
        if (($now - $previous).TotalSeconds -gt 5) {
            throw "No sample for $([int]($now - $previous).TotalSeconds) s: the machine slept. Run again."
        }
        $previous = $now
        $process.Refresh()
        if ($process.HasExited) { throw "nutch exited with code $($process.ExitCode)" }
        $cpu = $counter.NextValue() / $cores
        $privateWs = (Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($process.Id)").WorkingSetPrivate
        $samples.Add([pscustomobject]@{
                time             = (Get-Date).ToString('o')
                private_bytes_mb = [math]::Round($process.PrivateMemorySize64 / 1MB, 3)
                private_ws_mb    = [math]::Round($privateWs / 1MB, 3)
                working_set_mb   = [math]::Round($process.WorkingSet64 / 1MB, 3)
                cpu_percent      = [math]::Round($cpu, 4)
            })
    }
    if ($morpher -and $morpher.State -ne 'Running') {
        Receive-Job $morpher
        throw 'Morphing stopped during the measurement.'
    }
}
finally {
    if ($morpher) { Remove-Job $morpher -Force }
    if ($pipe) { $pipe.Dispose() }
    if (-not $process.HasExited) { Stop-Process -Id $process.Id }
    [void]$power::SetThreadExecutionState([uint32]'0x80000000')
}

# Invariant culture, so the CSV has decimal points on every locale.
[System.Threading.Thread]::CurrentThread.CurrentCulture = [cultureinfo]::InvariantCulture
$samples | Export-Csv $csv -NoTypeInformation
Write-Host "`n$($samples.Count) samples -> $csv`n"
foreach ($column in 'private_bytes_mb', 'private_ws_mb', 'working_set_mb', 'cpu_percent') {
    $m = $samples | Measure-Object -Property $column -Minimum -Average -Maximum
    Write-Host ([string]::Format([cultureinfo]::InvariantCulture,
            '{0,-18} min {1,9:0.000}  avg {2,9:0.000}  max {3,9:0.000}', $column, $m.Minimum, $m.Average, $m.Maximum))
}
