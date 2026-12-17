# Shared PowerShell 5.1/7 build helpers.
function Initialize-VertexMsvc {
    $previous = @{}
    if ($env:OS -ne 'Windows_NT' -or
        ((Get-Command cl.exe -CommandType Application -ErrorAction SilentlyContinue) -and $env:INCLUDE -and $env:LIB)) {
        return $previous
    }

    $vcvars = $null
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path -LiteralPath $vswhere -PathType Leaf) {
        $vcvars = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -find 'VC\Auxiliary\Build\vcvars64.bat' |
            Select-Object -First 1
    }
    if (-not $vcvars) {
        $portableRoot = Join-Path $env:LOCALAPPDATA 'Programs\VNotchBuildTools'
        $vcvars = Get-ChildItem -LiteralPath $portableRoot -Directory -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -as [version] } |
            Sort-Object { [version]$_.Name } -Descending |
            ForEach-Object { Join-Path $_.FullName 'vcvars64.bat' } |
            Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
            Select-Object -First 1
    }
    if (-not $vcvars) {
        throw 'MSVC x64 is missing. Install the Visual Studio Desktop development with C++ workload and a Windows SDK, or run from an initialized x64 developer shell.'
    }

    # A batch file can only change its own shell. Import the build variables
    # from that shell so Cargo, sccache and Tauri inherit the same toolchain.
    $start = New-Object Diagnostics.ProcessStartInfo
    $start.FileName = $env:ComSpec
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.StandardOutputEncoding = [Text.Encoding]::Unicode
    $start.EnvironmentVariables['VERTEX_VCVARS_FILE'] = $vcvars
    $start.Arguments = '/d /u /s /c ""%VERTEX_VCVARS_FILE%" >nul && set"'
    $shell = [Diagnostics.Process]::Start($start)
    try {
        $lines = $shell.StandardOutput.ReadToEnd() -split '\r?\n'
        $shell.WaitForExit()
        if ($shell.ExitCode -ne 0) { throw "MSVC initialization failed: $vcvars ($($shell.ExitCode))" }
    } finally { $shell.Dispose() }

    $names = @('PATH','INCLUDE','LIB','LIBPATH','EXTERNAL_INCLUDE','VCINSTALLDIR','VCToolsInstallDir',
        'VCToolsVersion','VSINSTALLDIR','WindowsSdkDir','WindowsSDKVersion','UniversalCRTSdkDir','UCRTVersion')
    try {
        foreach ($line in $lines) {
            $key, $value = $line -split '=', 2
            if ($names -contains $key) {
                $previous[$key] = [Environment]::GetEnvironmentVariable($key)
                [Environment]::SetEnvironmentVariable($key, $value)
            }
        }
        if (-not (Get-Command cl.exe -CommandType Application -ErrorAction SilentlyContinue) -or !$env:INCLUDE -or !$env:LIB) {
            throw "MSVC compiler, include or library paths are missing after loading $vcvars"
        }
    } catch {
        Restore-VertexMsvc $previous
        throw
    }
    return $previous
}

function Restore-VertexMsvc([hashtable]$Previous) {
    foreach ($key in $Previous.Keys) {
        [Environment]::SetEnvironmentVariable($key, $Previous[$key])
    }
}

function Remove-VertexBuildDirectory {
    param([Parameter(Mandatory=$true)][string]$LiteralPath, [Parameter(Mandatory=$true)][string]$WorkspaceRoot)
    $rootPath = [IO.Path]::GetFullPath($WorkspaceRoot).TrimEnd('\', '/')
    $targetPath = [IO.Path]::GetFullPath($LiteralPath)
    if (-not $targetPath.StartsWith($rootPath + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
        throw "Refusing to remove a build directory outside the workspace: $targetPath"
    }
    if (Test-Path -LiteralPath $targetPath) { Remove-Item -LiteralPath $targetPath -Recurse -Force }
}

function Test-VertexTcpPort {
    param([int]$Port, [int]$TimeoutMs = 200)
    $client = New-Object Net.Sockets.TcpClient
    try {
        $pending = $client.ConnectAsync('127.0.0.1', $Port)
        if (-not $pending.Wait($TimeoutMs)) {
            $null = $pending.ContinueWith({ param($t) $null = $t.Exception }, [System.Threading.Tasks.TaskContinuationOptions]::OnlyOnFaulted)
            return $false
        }
        return $client.Connected
    } catch { return $false }
    finally { $client.Dispose() }
}

function Stop-VertexProcessTree {
    param([System.Diagnostics.Process]$Process)
    if ($Process -and -not $Process.HasExited) {
        & taskkill.exe /PID $Process.Id /T /F 2>$null | Out-Null
        if (-not $Process.HasExited) { Stop-Process -Id $Process.Id -Force -ErrorAction SilentlyContinue }
    }
}

function Show-VertexFileInExplorer {
    param([Parameter(Mandatory=$true)][string]$LiteralPath)
    $item = Get-Item -LiteralPath $LiteralPath
    if (-not ('Vertex.BuildShell' -as [type])) {
        Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
namespace Vertex {
    public static class BuildShell {
        [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
        private static extern int SHParseDisplayName(string name, IntPtr context, out IntPtr pidl, uint attributes, out uint result);
        [DllImport("shell32.dll")]
        private static extern int SHOpenFolderAndSelectItems(IntPtr pidl, uint count, IntPtr children, uint flags);
        public static void Reveal(string path) {
            IntPtr pidl;
            uint attributes;
            Marshal.ThrowExceptionForHR(SHParseDisplayName(path, IntPtr.Zero, out pidl, 0, out attributes));
            try { Marshal.ThrowExceptionForHR(SHOpenFolderAndSelectItems(pidl, 0, IntPtr.Zero, 0)); }
            finally { Marshal.FreeCoTaskMem(pidl); }
        }
    }
}
"@
    }
    [Vertex.BuildShell]::Reveal($item.FullName)
}
