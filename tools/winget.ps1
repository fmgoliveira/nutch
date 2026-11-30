<#
.SYNOPSIS
Sends a published release to winget (microsoft/winget-pkgs).

.DESCRIPTION
Run it after the GitHub release vX.Y.Z has its nutch-X.Y.Z-setup.exe. It needs
Komac (winget install RussellBanks.Komac) and a GitHub token Komac can use to
fork winget-pkgs and open the pull request (komac token update).

    tools\winget.ps1 -Version 0.5.0

With -New it only writes the manifests for the first submission into
target\winget, from the installer the release serves; Komac can submit those
(komac submit target\winget\...) once they are checked by hand. Every later
release goes through the default path, which copies the previous manifests and
changes only the version, the URL and the hash.
#>
param(
    [Parameter(Mandatory)] [string]$Version,
    [switch]$New,
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'

$id = 'fmgoliveira.Nutch'
$url = "https://github.com/fmgoliveira/nutch/releases/download/v$Version/nutch-$Version-setup.exe"

if (-not $New) {
    if (-not (Get-Command komac -ErrorAction SilentlyContinue)) {
        throw 'Komac not found: winget install RussellBanks.Komac'
    }
    $submit = if ($DryRun) { @('--dry-run') } else { @('--submit') }
    komac update $id --version $Version --urls $url @submit
    if ($LASTEXITCODE) { throw "komac failed ($LASTEXITCODE)" }
    return
}

$download = Join-Path ([IO.Path]::GetTempPath()) "nutch-$Version-setup.exe"
Invoke-WebRequest $url -OutFile $download
$hash = (Get-FileHash $download -Algorithm SHA256).Hash
Remove-Item $download

$dir = Join-Path $PSScriptRoot "..\target\winget\manifests\f\fmgoliveira\Nutch\$Version"
New-Item -ItemType Directory -Force $dir | Out-Null
$schema = '1.10.0'
# UTF-8 without a byte order mark, as winget-pkgs has them.
function Write-Manifest([string]$Name, [Parameter(ValueFromPipeline)] [string]$Text) {
    process { [IO.File]::WriteAllText((Join-Path $dir $Name), $Text + "`n", [Text.UTF8Encoding]::new($false)) }
}
$header = "# yaml-language-server: `$schema=https://aka.ms/winget-manifest"

@"
$header.version.$schema.schema.json
PackageIdentifier: $id
PackageVersion: $Version
DefaultLocale: en-US
ManifestType: version
ManifestVersion: $schema
"@ | Write-Manifest "$id.yaml"

@"
$header.installer.$schema.schema.json
PackageIdentifier: $id
PackageVersion: $Version
MinimumOSVersion: 10.0.22631.0
InstallerType: inno
Scope: user
InstallModes:
- interactive
- silent
UpgradeBehavior: install
ReleaseDate: $(Get-Date -Format yyyy-MM-dd)
AppsAndFeaturesEntries:
- DisplayName: Nutch
  Publisher: The Nutch contributors
  ProductCode: '{6B0E3C1D-8A4F-4E8B-9C57-2F1D0A7E5B93}_is1'
Installers:
- Architecture: x64
  InstallerUrl: $url
  InstallerSha256: $hash
  ProductCode: '{6B0E3C1D-8A4F-4E8B-9C57-2F1D0A7E5B93}_is1'
ManifestType: installer
ManifestVersion: $schema
"@ | Write-Manifest "$id.installer.yaml"

@"
$header.defaultLocale.$schema.schema.json
PackageIdentifier: $id
PackageVersion: $Version
PackageLocale: en-US
Publisher: The Nutch contributors
PublisherUrl: https://github.com/fmgoliveira
PublisherSupportUrl: https://github.com/fmgoliveira/nutch/issues
PackageName: Nutch
PackageUrl: https://github.com/fmgoliveira/nutch
License: MIT
LicenseUrl: https://github.com/fmgoliveira/nutch/blob/main/LICENSE
ShortDescription: A Dynamic Island for Windows.
Description: |-
  One glass island at the top of the screen that takes the place of a status bar: clock, media,
  workspaces, system stats, quick controls, notifications and more, a hover away. Native Rust on
  the Windows compositor.
Moniker: nutch
Tags:
- dynamic-island
- notch
- status-bar
- taskbar
- glazewm
- rust
ReleaseNotesUrl: https://github.com/fmgoliveira/nutch/releases/tag/v$Version
ManifestType: defaultLocale
ManifestVersion: $schema
"@ | Write-Manifest "$id.locale.en-US.yaml"

Resolve-Path $dir
