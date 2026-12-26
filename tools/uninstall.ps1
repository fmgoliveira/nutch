<#
.SYNOPSIS
Removes what install.ps1 put on this machine.

.DESCRIPTION
Stops the installed Nutch, takes its hooks out of Claude Code's settings, removes
its autostart entry, its package, its entries
in the installed apps and the Start menu, the certificates it trusted (one
administrator prompt) and its folder. The config
(%USERPROFILE%\.config\nutch) and the logs and caches
(%LOCALAPPDATA%\nutch) stay; delete them by hand if wanted.

    powershell -ExecutionPolicy Bypass -File "$env:LOCALAPPDATA\Programs\nutch\uninstall.ps1"
#>
$ErrorActionPreference = 'Stop'
$target = Join-Path $env:LOCALAPPDATA 'Programs\nutch'

Get-Process nutch, nutch-settings -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith($target, [StringComparison]::OrdinalIgnoreCase) } |
    ForEach-Object { Stop-Process -Id $_.Id -Force; $_.WaitForExit(5000) | Out-Null }

$settings = Join-Path $target 'nutch-settings.exe'
if (Test-Path $settings) {
    $hooks = Start-Process $settings -ArgumentList '--disconnect-claude' -Wait -PassThru
    if ($hooks.ExitCode) { Write-Warning "Nutch's hooks are still in Claude Code's settings.json" }
}

$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$entry = (Get-ItemProperty $run -ErrorAction SilentlyContinue).Nutch
# Only an entry that starts the installed copy.
if ($entry -and $entry.IndexOf($target, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
    Remove-ItemProperty $run -Name 'Nutch'
}

Get-AppxPackage Nutch.Island | Remove-AppxPackage

Remove-Item 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Nutch' `
    -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item (Join-Path ([Environment]::GetFolderPath('Programs')) 'Nutch.lnk') `
    -Force -ErrorAction SilentlyContinue

$certs = @(Get-ChildItem Cert:\LocalMachine\TrustedPeople | Where-Object { $_.Subject -eq 'CN=Nutch Dev' })
if ($certs) {
    Write-Host 'Removing the trusted certificates (administrator prompt)'
    $remove = "Get-ChildItem Cert:\LocalMachine\TrustedPeople | Where-Object { `$_.Subject -eq 'CN=Nutch Dev' } | Remove-Item"
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($remove))
    Start-Process powershell.exe -Verb RunAs -Wait -ArgumentList '-NoProfile', '-EncodedCommand', $encoded
}

if (Test-Path $target) {
    # This script lives there too; PowerShell has read it already.
    Set-Location $env:TEMP
    [Environment]::CurrentDirectory = $env:TEMP
    Remove-Item $target -Recurse -Force
}
Write-Host 'Nutch is removed. The config and logs were left in place.'
