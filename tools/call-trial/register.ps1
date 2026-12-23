<#
.SYNOPSIS
Gives call-trial.exe its own package identity, or takes it away again.

.DESCRIPTION
Makes a certificate for the trial alone, valid for two days, and asks once for
administrator rights to trust it for packages. -Remove takes the package and
that certificate away again, which asks once more. Nutch's own package and its
certificates are not touched.

    register.ps1 -Folder <folder of call-trial.exe>
    register.ps1 -Folder <the same folder> -Remove
#>
param([Parameter(Mandatory)] [string]$Folder, [switch]$Remove)
$ErrorActionPreference = 'Stop'

$folder = (Resolve-Path $Folder).Path
# Which certificate is the trial's.
$note = Join-Path $folder 'call-trial.thumbprint'
$store = 'Cert:\LocalMachine\TrustedPeople'

function Invoke-Elevated([string]$Command) {
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($Command))
    Start-Process powershell.exe -Verb RunAs -Wait -ArgumentList '-NoProfile', '-EncodedCommand', $encoded
}

Get-AppxPackage Nutch.CallTrial | Remove-AppxPackage
if ($Remove) {
    if (-not (Test-Path $note)) { return }
    $thumbprint = (Get-Content $note -Raw).Trim()
    if ($thumbprint -notmatch '^[0-9A-F]{40}$') { throw "no thumbprint in $note" }
    if (Test-Path "$store\$thumbprint") { Invoke-Elevated "Remove-Item '$store\$thumbprint'" }
    if (Test-Path "$store\$thumbprint") { throw 'the certificate is still trusted' }
    $own = "Cert:\CurrentUser\My\$thumbprint"
    if (Test-Path $own) { Remove-Item $own -DeleteKey }
    Remove-Item $note
    Write-Host 'The package and its certificate are gone'
    return
}

if (-not (Test-Path (Join-Path $folder 'call-trial.exe'))) { throw "no call-trial.exe in $folder" }
if (Test-Path $note) { throw 'registered before: run it with -Remove first' }
$cert = New-SelfSignedCertificate -Type Custom -Subject 'CN=Nutch Dev' `
    -FriendlyName 'Nutch call trial' -KeyUsage DigitalSignature `
    -CertStoreLocation Cert:\CurrentUser\My -NotAfter (Get-Date).AddDays(2) `
    -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
Set-Content $note $cert.Thumbprint
$public = Join-Path $folder 'call-trial.cer'
Export-Certificate -Cert $cert -FilePath $public | Out-Null
Invoke-Elevated "Import-Certificate -FilePath '$($public -replace "'", "''")' -CertStoreLocation $store"
if (-not (Test-Path "$store\$($cert.Thumbprint)")) { throw 'the certificate was not trusted' }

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
