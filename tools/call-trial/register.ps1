<#
.SYNOPSIS
Gives call-trial.exe its own package identity, or takes it away again.

.DESCRIPTION
Signs with the certificate that tools\dev-cert.ps1 made (CN=Nutch Dev), which
Windows must trust already: this script changes no trust and never asks for
administrator rights. Nutch's own package is not touched.

    register.ps1 -Folder <folder of call-trial.exe>
    register.ps1 -Remove
#>
param([string]$Folder, [switch]$Remove)
$ErrorActionPreference = 'Stop'

Get-AppxPackage Nutch.CallTrial | Remove-AppxPackage
if ($Remove) { return }

$folder = (Resolve-Path $Folder).Path
if (-not (Test-Path (Join-Path $folder 'call-trial.exe'))) { throw "no call-trial.exe in $folder" }
$cert = Get-ChildItem Cert:\CurrentUser\My |
    Where-Object { $_.Subject -eq 'CN=Nutch Dev' -and $_.NotAfter -gt (Get-Date) -and
        (Test-Path "Cert:\LocalMachine\TrustedPeople\$($_.Thumbprint)") } |
    Select-Object -First 1
if (-not $cert) { throw 'no trusted Nutch Dev certificate: run tools\dev-cert.ps1 first' }

function Find-SdkTool([string]$Name) {
    $found = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\$Name" -ErrorAction SilentlyContinue |
        Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
    if (-not $found) { throw "$Name not found: install the Windows SDK" }
    $found.FullName
}
$stage = Join-Path ([IO.Path]::GetTempPath()) "call-trial-$PID"
New-Item -ItemType Directory -Force $stage | Out-Null
$package = Join-Path $folder 'call-trial.msix'
try {
    Copy-Item (Join-Path $PSScriptRoot 'AppxManifest.xml') $stage
    & (Find-SdkTool 'makeappx.exe') pack /o /nv /d $stage /p $package | Out-Null
    if ($LASTEXITCODE) { throw "makeappx failed ($LASTEXITCODE)" }
    & (Find-SdkTool 'signtool.exe') sign /q /fd SHA256 /sha1 $cert.Thumbprint $package
    if ($LASTEXITCODE) { throw "signtool failed ($LASTEXITCODE)" }
} finally {
    Remove-Item -Recurse -Force $stage -Confirm:$false
}
Copy-Item -Recurse -Force (Join-Path $PSScriptRoot '..\..\packaging\assets') $folder
Add-AppxPackage -Path $package -ExternalLocation $folder
Write-Host "Registered for $folder"
