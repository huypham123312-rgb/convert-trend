param(
    [Parameter(Mandatory)][string]$Version,
    [string]$Notes = ''
)
# Writes latest.json for the in-app updater from the signed NSIS build.
# Build first with TAURI_SIGNING_PRIVATE_KEY set, so the .sig file exists.
# Upload latest.json and ConvertTrend_<Version>_x64-setup.exe to the release.
$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$bundle = Join-Path $root 'target\release\bundle\nsis'
$installer = Join-Path $bundle "Convert Trend_${Version}_x64-setup.exe"
$sig = "$installer.sig"
foreach ($f in @($installer, $sig)) {
    if (-not (Test-Path -LiteralPath $f)) { throw "Missing $f - build with the signing key first." }
}
# Release assets must not contain spaces; the app downloads this exact URL.
$assetName = "ConvertTrend_${Version}_x64-setup.exe"
$outDir = Join-Path $bundle 'release'
New-Item -ItemType Directory -Force $outDir | Out-Null
Copy-Item -LiteralPath $installer -Destination (Join-Path $outDir $assetName) -Force
$manifest = [ordered]@{
    version   = $Version
    notes     = $Notes
    pub_date  = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    platforms = [ordered]@{
        'windows-x86_64' = [ordered]@{
            signature = (Get-Content -LiteralPath $sig -Raw).Trim()
            url       = "https://github.com/huypham123312-rgb/convert-trend/releases/download/v$Version/$assetName"
        }
    }
}
$json = $manifest | ConvertTo-Json -Depth 5
[IO.File]::WriteAllText((Join-Path $outDir 'latest.json'), $json, (New-Object Text.UTF8Encoding $false))
Write-Host "Release files in $outDir"
