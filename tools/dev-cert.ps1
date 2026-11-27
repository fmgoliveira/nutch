<#
.SYNOPSIS
Gives a local build its package identity: a self-signed certificate, the sparse
package signed with it, and the package registered for the folder of the build.

.DESCRIPTION
The certificate (CN=Nutch Dev) is made once, in your own certificate store.
Trusting it for packages needs administrator rights, asked for once with a
Windows prompt; nothing else runs elevated.

Undo with:
    Get-AppxPackage Nutch.Island | Remove-AppxPackage
and remove "Nutch Dev" from Local Computer > Trusted People (certlm.msc).

.PARAMETER ExternalLocation
The folder that holds nutch.exe.
#>
param(
    [string]$ExternalLocation = (Join-Path $PSScriptRoot '..\target\release')
)
$ErrorActionPreference = 'Stop'
$subject = 'CN=Nutch Dev'

$folder = (Resolve-Path $ExternalLocation).Path
if (-not (Test-Path (Join-Path $folder 'nutch.exe'))) {
    throw "no nutch.exe in $folder (build it, or pass -ExternalLocation)"
}

$cert = Get-ChildItem Cert:\CurrentUser\My |
    Where-Object { $_.Subject -eq $subject -and $_.NotAfter -gt (Get-Date).AddDays(30) } |
    Select-Object -First 1
if (-not $cert) {
    Write-Host "Making a self-signed certificate $subject"
    $cert = New-SelfSignedCertificate -Type Custom -Subject $subject `
        -KeyUsage DigitalSignature -CertStoreLocation Cert:\CurrentUser\My `
        -NotAfter (Get-Date).AddYears(3) `
        -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
}

if (-not (Test-Path "Cert:\LocalMachine\TrustedPeople\$($cert.Thumbprint)")) {
    Write-Host 'Trusting it for packages (administrator prompt)'
    $public = Join-Path $folder 'nutch.cer'
    Export-Certificate -Cert $cert -FilePath $public | Out-Null
    $import = "Import-Certificate -FilePath '$($public -replace "'", "''")' -CertStoreLocation Cert:\LocalMachine\TrustedPeople"
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($import))
    Start-Process powershell.exe -Verb RunAs -Wait -ArgumentList '-NoProfile', '-EncodedCommand', $encoded
    if (-not (Test-Path "Cert:\LocalMachine\TrustedPeople\$($cert.Thumbprint)")) {
        throw 'the certificate was not trusted'
    }
}

$package = & (Join-Path $PSScriptRoot 'package.ps1') -Thumbprint $cert.Thumbprint -Out $folder

# The manifest names the logos relative to the folder of the programs.
Copy-Item -Recurse -Force (Join-Path $PSScriptRoot '..\packaging\assets') $folder

Get-AppxPackage Nutch.Island | Remove-AppxPackage
Add-AppxPackage -Path $package -ExternalLocation $folder
Write-Host "Registered. Start $folder\nutch.exe again for it to take effect."
