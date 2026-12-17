param(
    [Parameter(Mandatory)][string]$Destination
)
# Copies the buildable source into the public repo checkout. Internal notes
# (agent rules, plans, handoff, sample images) stay in the private repo.
$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$dest = [IO.Path]::GetFullPath($Destination)
if (-not (Test-Path -LiteralPath (Join-Path $dest '.git'))) { throw "Not a git checkout: $dest" }
if ($dest.StartsWith($root, [StringComparison]::OrdinalIgnoreCase)) { throw 'Destination must be outside this repo' }

# Windows PowerShell 5.1 reads a BOM-less script as ANSI, so a literal 'mẫu/'
# here never matched and the sample images leaked. Build it from code points.
$samples = 'm' + [char]0x1EAB + 'u/'
$excluded = @('.claude/', 'docs/', $samples, 'AGENTS.md')
Push-Location $root
try {
    # git prints UTF-8 paths; decode them as such regardless of the console code page.
    [Console]::OutputEncoding = [Text.Encoding]::UTF8
    $files = git -c core.quotepath=off ls-files --cached --others --exclude-standard
    if ($LASTEXITCODE) { throw 'git ls-files failed' }
} finally { Pop-Location }
$files = $files | Where-Object { $f = $_; -not ($excluded | Where-Object { $f -eq $_ -or $f.StartsWith($_) }) }

# Replace the tracked tree wholesale so files deleted here disappear there too.
Get-ChildItem -LiteralPath $dest -Force | Where-Object { $_.Name -ne '.git' } | Remove-Item -Recurse -Force
foreach ($f in $files) {
    $src = Join-Path $root $f
    if (-not (Test-Path -LiteralPath $src -PathType Leaf)) { continue }
    $target = Join-Path $dest $f
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target))
    Copy-Item -LiteralPath $src -Destination $target
}
Write-Output ("Exported {0} files to {1}" -f $files.Count, $dest)
