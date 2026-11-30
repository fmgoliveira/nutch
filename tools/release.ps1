<#
.SYNOPSIS
Makes the release zip from a release build.

.DESCRIPTION
Gathers nutch.exe, nutch-settings.exe, the sparse package, the public
certificate, the package logos and the install scripts into
<Out>\nutch-<Version>.zip, and compiles <Out>\nutch-<Version>-setup.exe from
the same files when Inno Setup 6 is installed. The package is signed with -Thumbprint; without it,
with a throwaway certificate whose private key is deleted again, so that none
is ever stored (this is what the release workflow does).
#>
param(
    [string]$Version = '0.1.0',
    [string]$Build = (Join-Path $PSScriptRoot '..\target\release'),
    [string]$Out = (Join-Path $PSScriptRoot '..\target\dist'),
    [string]$Thumbprint
)
$ErrorActionPreference = 'Stop'
# A plain full path: actions/upload-artifact rejects paths with `..` in them.
$Out = [IO.Path]::GetFullPath($Out)

$stage = Join-Path $Out "nutch-$Version"
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force -Confirm:$false }
New-Item -ItemType Directory -Force $stage | Out-Null
foreach ($exe in 'nutch.exe', 'nutch-settings.exe', 'nutch_trayhook.dll') {
    Copy-Item (Join-Path $Build $exe) $stage
}
Copy-Item (Join-Path $PSScriptRoot '..\packaging\assets') $stage -Recurse
Copy-Item (Join-Path $PSScriptRoot 'install.ps1'), (Join-Path $PSScriptRoot 'uninstall.ps1'), (Join-Path $PSScriptRoot 'identity.ps1') $stage

$throwaway = $null
if (-not $Thumbprint) {
    $throwaway = New-SelfSignedCertificate -Type Custom -Subject 'CN=Nutch Dev' `
        -KeyUsage DigitalSignature -CertStoreLocation Cert:\CurrentUser\My `
        -NotAfter (Get-Date).AddYears(3) `
        -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
    $Thumbprint = $throwaway.Thumbprint
}
try {
    & (Join-Path $PSScriptRoot 'package.ps1') -Thumbprint $Thumbprint -Out $stage -Version $Version | Out-Null
    Export-Certificate -Cert "Cert:\CurrentUser\My\$Thumbprint" -FilePath (Join-Path $stage 'nutch.cer') | Out-Null
} finally {
    if ($throwaway) {
        Remove-Item "Cert:\CurrentUser\My\$($throwaway.Thumbprint)" -DeleteKey -Confirm:$false
    }
}

$zip = Join-Path $Out "nutch-$Version.zip"
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -Force
$zip

# The installer winget runs (packaging/nutch.iss), when Inno Setup 6 is here:
# winget install JRSoftware.InnoSetup
$iscc = @(
    (Get-Command iscc.exe -ErrorAction SilentlyContinue).Source
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if ($iscc) {
    & $iscc /Q "/DVersion=$Version" "/DStage=$stage" "/O$Out" (Join-Path $PSScriptRoot '..\packaging\nutch.iss')
    if ($LASTEXITCODE) { throw "iscc failed ($LASTEXITCODE)" }
    Join-Path $Out "nutch-$Version-setup.exe"
} else {
    Write-Warning 'Inno Setup 6 not found: no installer made'
}
