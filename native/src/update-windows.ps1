$ErrorActionPreference = 'Stop'
$stage = $env:QUIRELOFT_UPDATE_STAGE
$target = $env:QUIRELOFT_UPDATE_TARGET
$installer = $null
$failed = $false
try {
    if ([int]$env:QUIRELOFT_OLD_PROCESS -gt 0) {
        $parent = Get-Process -Id ([int]$env:QUIRELOFT_OLD_PROCESS) -ErrorAction SilentlyContinue
        if ($parent -and !$parent.WaitForExit(60000)) { throw 'The old process did not exit.' }
    }
    # Windows PowerShell may lack Get-FileHash. Verify using a single file handle.
    $stream = [IO.File]::OpenRead($stage)
    try {
        if ($stream.Length -ne [long]$env:QUIRELOFT_UPDATE_SIZE) {
            throw 'Update size verification failed.'
        }
        $sha256 = [System.Security.Cryptography.SHA256]::Create()
        try {
            $digest = [BitConverter]::ToString($sha256.ComputeHash($stream)).Replace('-', '')
            if ($digest -ne $env:QUIRELOFT_UPDATE_DIGEST) {
                throw 'Update verification failed.'
            }
        } finally {
            $sha256.Dispose()
        }
    } finally {
        $stream.Dispose()
    }
    if ($env:QUIRELOFT_UPDATE_INSTALLER -eq '1') {
        $folder = [IO.Path]::GetDirectoryName($target)
        $installer = "$stage.exe"
        [IO.File]::Move($stage, $installer)
        $info = New-Object Diagnostics.ProcessStartInfo
        $info.FileName = $installer
        # NSIS consumes the entire remainder after its final /D= argument.
        $info.Arguments = "/S /ACCEPTLICENSE=1 /D=$folder"
        $info.UseShellExecute = $false
        $process = [Diagnostics.Process]::Start($info)
        $process.WaitForExit()
        if ($process.ExitCode -ne 0) { throw "Installer exited with code $($process.ExitCode)." }
        $newTarget = Join-Path $folder 'quireloft.exe'
        if (Test-Path -LiteralPath $newTarget -PathType Leaf) { $target = $newTarget }
    } else {
        $backup = "$stage.previous"
        [IO.File]::Replace($stage, $target, $backup)
        Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue
    }
} catch {
    $failed = $true
    $env:QUIRELOFT_UPDATE_ERROR = $_.Exception.Message
    if ($env:QUIRELOFT_UPDATE_RELAUNCH -eq '0' -and $env:QUIRELOFT_UPDATE_ERROR_FILE) {
        try {
            [IO.File]::WriteAllText($env:QUIRELOFT_UPDATE_ERROR_FILE, $env:QUIRELOFT_UPDATE_ERROR)
        } catch { }
    }
} finally {
    Remove-Item -LiteralPath $stage -Force -ErrorAction SilentlyContinue
    if ($installer) { Remove-Item -LiteralPath $installer -Force -ErrorAction SilentlyContinue }
}
if ($env:QUIRELOFT_UPDATE_RELAUNCH -ne '0') {
    Start-Process -FilePath $target
} elseif ($failed) {
    exit 1
} else {
    exit 0
}
