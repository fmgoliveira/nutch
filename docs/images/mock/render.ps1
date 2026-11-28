<#
.SYNOPSIS
Renders the README mock-ups in mock.html to docs/images/*.png at twice their size.

.DESCRIPTION
Uses a headless Chromium: pass -Chrome, or it takes the newest one Playwright
installed under %LOCALAPPDATA%\ms-playwright. Needs the Segoe UI Variable and
Segoe Fluent Icons fonts, so run it on Windows 11.
#>
param([string]$Chrome)
$ErrorActionPreference = 'Stop'
if (-not $Chrome) {
    $Chrome = Get-ChildItem "$env:LOCALAPPDATA\ms-playwright" -Recurse -Filter chrome-headless-shell.exe |
        Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
}
if (-not $Chrome) { throw 'no headless Chromium found; pass -Chrome' }
$page = 'file:///' + (Join-Path $PSScriptRoot 'mock.html').Replace('\', '/')
$out = Split-Path $PSScriptRoot
$profile = Join-Path ([IO.Path]::GetTempPath()) 'nutch-mock-chrome'
# Each island's size in CSS pixels: its content plus padding.
$shots = [ordered]@{ compact = '440,36'; home = '640,292'; system = '640,388'; controls = '640,320'; inbox = '640,460' }
foreach ($name in $shots.Keys) {
    Start-Process -FilePath $Chrome -Wait -WindowStyle Hidden -ArgumentList @(
        '--disable-gpu', '--hide-scrollbars', "--user-data-dir=$profile",
        '--force-device-scale-factor=2', '--default-background-color=00000000',
        "--window-size=$($shots[$name])", "--screenshot=$(Join-Path $out "$name.png")", "$page`?$name")
    "$name.png"
}
