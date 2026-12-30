[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Tag,
    [Parameter(Mandatory = $true)][string]$Out
)
# The Windows Flutter app of a release: build_windows.ps1 (the engine library and the app, CPU), then the
# runner's Release bundle zipped as ggtts-<Tag>-flutter-windows-x64.zip in $Out. Refuses a bundle without the app,
# the engine library or Flutter's runtime, so a release never ships an app that cannot start. release.yml runs it on
# the tagged commit and ci.yml on pull requests that touch the Flutter build.
$ErrorActionPreference = 'Stop'
$app = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
& (Join-Path $PSScriptRoot 'build_windows.ps1') -ReleaseTag $Tag
$bundle = Join-Path $app 'build/windows/x64/runner/Release'
foreach ($need in @('ggtts_app.exe', 'ggtts_ffi.dll', 'flutter_windows.dll', 'data/app.so', 'data/icudtl.dat')) {
    $f = Join-Path $bundle $need
    if (-not (Test-Path -LiteralPath $f -PathType Leaf) -or (Get-Item -LiteralPath $f).Length -eq 0) {
        throw "release_windows: the bundle has no $need ($bundle)"
    }
}
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$name = "ggtts-$Tag-flutter-windows-x64"
$stage = Join-Path ([System.IO.Path]::GetTempPath()) $name
if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
Copy-Item -LiteralPath $bundle -Destination $stage -Recurse
$zip = Join-Path (Resolve-Path $Out).Path "$name.zip"
if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
Compress-Archive -Path $stage -DestinationPath $zip
Remove-Item -LiteralPath $stage -Recurse -Force
Write-Host "release_windows: $zip"
