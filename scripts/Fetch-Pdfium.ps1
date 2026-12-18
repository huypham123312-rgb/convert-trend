param(
    # Use an already downloaded archive instead of fetching it again.
    [string]$Archive
)
# Puts the pinned PDFium build in engines/pdfium/ so `tauri build` can ship it
# next to the app. Binaries are never committed; this pin is the record.
# Source: https://github.com/bblanchon/pdfium-binaries (BSD-3-Clause / Apache-2.0).
# The tag must match the `pdfium_latest` API level of the pdfium-render crate.
$ErrorActionPreference = 'Stop'
$tag = 'chromium/8179'
$sha256 = '836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6'
$url = "https://github.com/bblanchon/pdfium-binaries/releases/download/$tag/pdfium-win-x64.tgz"

$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$dest = Join-Path $root 'engines\pdfium'
$work = Join-Path ([IO.Path]::GetTempPath()) ("convert-trend-pdfium-" + [guid]::NewGuid())
[void][IO.Directory]::CreateDirectory($work)
try {
    if (-not $Archive) {
        $Archive = Join-Path $work 'pdfium-win-x64.tgz'
        Write-Output "Downloading $url"
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        Invoke-WebRequest -Uri $url -OutFile $Archive -UseBasicParsing
    }
    $actual = (Get-FileHash -LiteralPath $Archive -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $sha256) { throw "SHA-256 mismatch: expected $sha256, got $actual" }

    # Windows' own tar.exe; Git's tar misreads drive letters as remote hosts.
    & "$env:SystemRoot\System32\tar.exe" -xzf $Archive -C $work
    if ($LASTEXITCODE) { throw 'tar failed' }
    if (Test-Path -LiteralPath $dest) { Remove-Item -LiteralPath $dest -Recurse -Force }
    [void][IO.Directory]::CreateDirectory((Join-Path $dest 'bin'))
    Copy-Item -LiteralPath (Join-Path $work 'bin\pdfium.dll') -Destination (Join-Path $dest 'bin')
    Copy-Item -LiteralPath (Join-Path $work 'LICENSE') -Destination (Join-Path $dest 'bin\PDFIUM-LICENSE.txt')
    # PDFium and the libraries built into it (FreeType, libjpeg-turbo, ...) each require their notice.
    Copy-Item -LiteralPath (Join-Path $work 'licenses') -Destination (Join-Path $dest 'bin\pdfium-licenses') -Recurse
    Write-Output ("PDFium ready in {0} ({1:N1} MB)" -f $dest, ((Get-Item (Join-Path $dest 'bin\pdfium.dll')).Length / 1MB))
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
