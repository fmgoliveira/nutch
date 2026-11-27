<#
.SYNOPSIS
Builds and signs the sparse package (packaging/AppxManifest.xml).

.DESCRIPTION
Writes nutch.msix into -Out and signs it with the code signing certificate
-Thumbprint from Cert:\CurrentUser\My. Uses makeappx and signtool from the
Windows SDK.
#>
param(
    [Parameter(Mandatory)] [string]$Thumbprint,
    [Parameter(Mandatory)] [string]$Out
)
$ErrorActionPreference = 'Stop'

function Find-SdkTool([string]$Name) {
    $found = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\$Name" -ErrorAction SilentlyContinue |
        Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
    if (-not $found) { throw "$Name not found: install the Windows SDK" }
    $found.FullName
}

$manifest = Join-Path $PSScriptRoot '..\packaging'
New-Item -ItemType Directory -Force $Out | Out-Null
$package = Join-Path (Resolve-Path $Out) 'nutch.msix'

# The package holds the manifest alone; the programs stay outside it.
$stage = Join-Path ([IO.Path]::GetTempPath()) "nutch-msix-$PID"
New-Item -ItemType Directory -Force $stage | Out-Null
try {
    Copy-Item (Join-Path $manifest 'AppxManifest.xml') $stage
    & (Find-SdkTool 'makeappx.exe') pack /o /nv /d $stage /p $package | Out-Null
    if ($LASTEXITCODE) { throw "makeappx failed ($LASTEXITCODE)" }
    & (Find-SdkTool 'signtool.exe') sign /q /fd SHA256 /sha1 $Thumbprint $package
    if ($LASTEXITCODE) { throw "signtool failed ($LASTEXITCODE)" }
} finally {
    Remove-Item -Recurse -Force $stage -Confirm:$false
}
$package
