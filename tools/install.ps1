<#
.SYNOPSIS
Installs Nutch from an unpacked release for the current user.

.DESCRIPTION
Copies the programs to %LOCALAPPDATA%\Programs\nutch, trusts the release's
certificate for packages (one administrator prompt, for that alone), registers
the sparse package that gives Nutch its identity, lists Nutch in the installed
apps and the Start menu, starts Nutch with Windows and starts it now. Run it
again to update.

    powershell -ExecutionPolicy Bypass -File install.ps1

.PARAMETER NoAutostart
Leave "start with Windows" as it is.
#>
param([switch]$NoAutostart)
$ErrorActionPreference = 'Stop'

$source = $PSScriptRoot
$target = Join-Path $env:LOCALAPPDATA 'Programs\nutch'
$files = 'nutch.exe', 'nutch-settings.exe', 'nutch_trayhook.dll', 'nutch.msix', 'nutch.cer', 'uninstall.ps1'
foreach ($file in $files + 'assets') {
    if (-not (Test-Path (Join-Path $source $file))) {
        throw "$file is missing: run this from the unpacked release zip"
    }
}

# The running copy holds its files.
Get-Process nutch, nutch-settings -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith($target, [StringComparison]::OrdinalIgnoreCase) } |
    ForEach-Object { Stop-Process -Id $_.Id -Force; $_.WaitForExit(5000) | Out-Null }

New-Item -ItemType Directory -Force $target | Out-Null
# Explorer may still hold the old tray hook; it can be renamed but not replaced.
$hook = Join-Path $target 'nutch_trayhook.dll'
Get-ChildItem $target -Filter 'nutch_trayhook.old*' | Remove-Item -Force -ErrorAction SilentlyContinue
if (Test-Path $hook) {
    Remove-Item $hook -Force -ErrorAction SilentlyContinue
    if (Test-Path $hook) { Rename-Item $hook "nutch_trayhook.old-$(Get-Date -Format yyyyMMddHHmmss)" }
}
foreach ($file in $files) { Copy-Item (Join-Path $source $file) $target -Force }
Copy-Item (Join-Path $source 'assets') $target -Recurse -Force

$cert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2 (Join-Path $target 'nutch.cer')
$trusted = "Cert:\LocalMachine\TrustedPeople\$($cert.Thumbprint)"
if (-not (Test-Path $trusted)) {
    Write-Host 'Trusting the release certificate for packages (administrator prompt)'
    $public = (Join-Path $target 'nutch.cer') -replace "'", "''"
    $import = "Import-Certificate -FilePath '$public' -CertStoreLocation Cert:\LocalMachine\TrustedPeople"
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($import))
    Start-Process powershell.exe -Verb RunAs -Wait -ArgumentList '-NoProfile', '-EncodedCommand', $encoded
    if (-not (Test-Path $trusted)) { throw 'the certificate was not trusted' }
}

Get-AppxPackage Nutch.Island | Remove-AppxPackage
Add-AppxPackage -Path (Join-Path $target 'nutch.msix') -ExternalLocation $target

$island = Join-Path $target 'nutch.exe'

# Settings > Apps > Installed apps, for this user, with its Uninstall button.
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Nutch'
New-Item $entry -Force | Out-Null
$uninstall = Join-Path $target 'uninstall.ps1'
$size = (Get-ChildItem $target -Recurse -File | Measure-Object Length -Sum).Sum
$text = @{
    DisplayName     = 'Nutch'
    DisplayVersion  = (Get-AppxPackage Nutch.Island).Version
    Publisher       = 'Nutch Dev'
    DisplayIcon     = "$island,0"
    InstallLocation = $target
    InstallDate     = Get-Date -Format yyyyMMdd
    UninstallString = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$uninstall`""
}
foreach ($name in $text.Keys) {
    New-ItemProperty $entry -Name $name -Value ([string]$text[$name]) -PropertyType String -Force | Out-Null
}
foreach ($number in @{ EstimatedSize = [int]($size / 1KB); NoModify = 1; NoRepair = 1 }.GetEnumerator()) {
    New-ItemProperty $entry -Name $number.Key -Value $number.Value -PropertyType DWord -Force | Out-Null
}

# Starting it again while it runs opens the settings.
$shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut(
    (Join-Path ([Environment]::GetFolderPath('Programs')) 'Nutch.lnk'))
$shortcut.TargetPath = $island
$shortcut.WorkingDirectory = $target
$shortcut.Description = 'A notch for Windows'
$shortcut.Save()

if (-not $NoAutostart) {
    # The same value the settings app's "Start with Windows" switch writes.
    Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'Nutch' -Value "`"$island`""
}
Start-Process $island
Write-Host "Nutch is installed in $target"
