param(
    # Use an already downloaded archive instead of fetching it again.
    [string]$Zip
)
# Puts the pinned LGPL FFmpeg build in engines/ffmpeg/ so `tauri build` can ship
# it next to the app. The binaries are never committed; this script and its
# SHA-256 pin are the record of exactly what the installer contains.
# Source: https://github.com/BtbN/FFmpeg-Builds (LGPL variant: no libx264/x265).
$ErrorActionPreference = 'Stop'
$tag = 'autobuild-2026-12-17-12-44'
$name = 'ffmpeg-n9.1-54-gc04ebf51dc-win64-lgpl-shared-9.1'
$sha256 = 'fa251a7ea45e3055748c08bd35d783633b1b95eaffc27956e8e59b236b3311c5'
$url = "https://github.com/BtbN/FFmpeg-Builds/releases/download/$tag/$name.zip"
$keep = @(
    'ffmpeg.exe', 'ffprobe.exe',
    'avcodec-63.dll', 'avdevice-63.dll', 'avfilter-12.dll', 'avformat-63.dll',
    'avutil-61.dll', 'swresample-7.dll', 'swscale-10.dll'
)

$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$dest = Join-Path $root 'engines\ffmpeg'
$work = Join-Path ([IO.Path]::GetTempPath()) ("convert-trend-ffmpeg-" + [guid]::NewGuid())
[void][IO.Directory]::CreateDirectory($work)
try {
    if (-not $Zip) {
        $Zip = Join-Path $work "$name.zip"
        Write-Output "Downloading $url"
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        Invoke-WebRequest -Uri $url -OutFile $Zip -UseBasicParsing
    }
    $actual = (Get-FileHash -LiteralPath $Zip -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $sha256) { throw "SHA-256 mismatch: expected $sha256, got $actual" }

    Expand-Archive -LiteralPath $Zip -DestinationPath $work -Force
    $src = Join-Path $work $name
    if (Test-Path -LiteralPath $dest) { Remove-Item -LiteralPath $dest -Recurse -Force }
    [void][IO.Directory]::CreateDirectory((Join-Path $dest 'bin'))
    foreach ($f in $keep) {
        Copy-Item -LiteralPath (Join-Path $src "bin\$f") -Destination (Join-Path $dest 'bin')
    }
    # LGPL: ship the licence text and say where the matching source lives.
    Copy-Item -LiteralPath (Join-Path $src 'LICENSE.txt') -Destination (Join-Path $dest 'bin\FFMPEG-LICENSE.txt')
    $readme = @(
        'FFmpeg (LGPL build, licence in FFMPEG-LICENSE.txt) is bundled unmodified and loaded as separate DLLs.',
        "Build: $name",
        "Binaries: $url",
        'Build scripts: https://github.com/BtbN/FFmpeg-Builds',
        'FFmpeg source: https://ffmpeg.org/download.html (git.ffmpeg.org/ffmpeg.git, branch release/9.1)',
        'You may replace these DLLs with your own compatible build.'
    )
    Set-Content -LiteralPath (Join-Path $dest 'bin\FFMPEG-README.txt') -Value $readme -Encoding ascii
    $size = (Get-ChildItem -LiteralPath (Join-Path $dest 'bin') | Measure-Object Length -Sum).Sum
    Write-Output ("FFmpeg ready in {0} ({1:N1} MB)" -f $dest, ($size / 1MB))
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
