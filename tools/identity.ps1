<#
.SYNOPSIS
Gives the installed Nutch its package identity (the sparse package, D22).

.DESCRIPTION
Registers nutch.msix from this folder with this folder as its external
location. The package is signed with the release's own certificate, so Windows
must trust nutch.cer for packages first: that takes one administrator prompt,
for that alone. With the identity, Nutch can read the notification center and
ask for location, Wi-Fi and radios as an app.

    powershell -ExecutionPolicy Bypass -File identity.ps1

.PARAMETER IfTrusted
Register only when Windows already trusts the certificate, and never prompt.
The installer runs this after every update.
#>
param([switch]$IfTrusted)
$ErrorActionPreference = 'Stop'

$here = $PSScriptRoot
$public = Join-Path $here 'nutch.cer'
$cert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2 $public
$trusted = "Cert:\LocalMachine\TrustedPeople\$($cert.Thumbprint)"
if (-not (Test-Path $trusted)) {
    if ($IfTrusted) { return }
    Write-Host 'Trusting the release certificate for packages (administrator prompt)'
    $quoted = $public -replace "'", "''"
    $import = "Import-Certificate -FilePath '$quoted' -CertStoreLocation Cert:\LocalMachine\TrustedPeople"
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($import))
    Start-Process powershell.exe -Verb RunAs -Wait -ArgumentList '-NoProfile', '-EncodedCommand', $encoded
    if (-not (Test-Path $trusted)) { throw 'the certificate was not trusted' }
}

Get-AppxPackage Nutch.Island | Remove-AppxPackage
Add-AppxPackage -Path (Join-Path $here 'nutch.msix') -ExternalLocation $here
