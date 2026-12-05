param(
    [Parameter(Mandatory)][string]$Setup,
    [Parameter(Mandatory)][string]$PreviousSetup
)

$ErrorActionPreference = 'Stop'
$Setup = (Resolve-Path -LiteralPath $Setup).Path
$PreviousSetup = (Resolve-Path -LiteralPath $PreviousSetup).Path
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\QuireloftNative'
$preferences = 'HKCU:\Software\Quireloft\Native'
$progId = 'Quireloft.Native.Document'
$pdf = 'HKCU:\Software\Classes\.pdf'

if ((Test-Path $uninstallKey) -or (Test-Path $preferences)) {
    throw 'Run the installer tests from a Windows account without Quireloft installed.'
}

function Invoke-Installer([string]$File, [string]$Arguments, [bool]$ShouldSucceed = $true) {
    $start = [Diagnostics.ProcessStartInfo]::new($File, $Arguments)
    $start.UseShellExecute = $false
    $process = [Diagnostics.Process]::Start($start)
    try {
        if (!$process.WaitForExit(90000)) {
            $process.Kill($true)
            throw "Installer did not finish: $File"
        }
        if (($process.ExitCode -eq 0) -ne $ShouldSucceed) {
            throw "$File returned $($process.ExitCode) for $Arguments"
        }
    } finally {
        $process.Dispose()
    }
}

function Test-OpenWith([string]$Extension) {
    $key = Get-Item "HKCU:\Software\Classes\$Extension\OpenWithProgids" -ErrorAction SilentlyContinue
    return $null -ne $key -and $progId -in $key.GetValueNames()
}

$root = Join-Path ([IO.Path]::GetTempPath()) "Quireloft install test $([guid]::NewGuid())"
$original = Join-Path $root 'Previous native build'
$destination = Join-Path $root 'New native build'
$startMenuShortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Quireloft.lnk'
$desktopShortcut = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'Quireloft.lnk'
$oldStartMenuShortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Quireloft Native.lnk'
$state = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Quireloft'
$workspace = Join-Path $state "test-$([guid]::NewGuid()).txt"
$before = (Get-Item $pdf -ErrorAction SilentlyContinue)?.GetValue('')
New-Item -ItemType Directory -Path $root, $state -Force | Out-Null
Set-Content -LiteralPath $workspace -Value 'Retain this workspace file'
try {
    Invoke-Installer $Setup "/S /D=$destination" $false
    if (Test-Path $destination) { throw 'Installation without license consent changed the destination.' }

    Invoke-Installer $Setup "/S /ACCEPTLICENSE=1 /D=$destination"
    if ((Test-OpenWith '.pdf') -or (Get-ItemPropertyValue $preferences FileAssociations) -ne 0) {
        throw 'File registration must be opt-in on a fresh installation.'
    }
    if (!(Test-Path -LiteralPath $startMenuShortcut) -or (Test-Path -LiteralPath $desktopShortcut)) {
        throw 'A fresh install must enable only the Start menu shortcut by default.'
    }
    Invoke-Installer (Join-Path $destination 'uninstall.exe') "/S _?=$destination"
    if (Test-Path -LiteralPath $startMenuShortcut) { throw 'Uninstall left the Start menu shortcut.' }

    Invoke-Installer $PreviousSetup "/S /ACCEPTLICENSE=1 /D=$original"
    if (!(Test-OpenWith '.pdf')) { throw 'The previous installer did not register PDFs.' }
    $oldExe = Join-Path $original 'quireloft-native.exe'
    $opened = [IO.File]::Open($oldExe, 'Open', 'Read', 'Read')
    try {
        Invoke-Installer $Setup "/S /ACCEPTLICENSE=1 /D=$destination" $false
        if (!(Test-Path $oldExe)) { throw 'The installer removed a locked installation.' }
    } finally {
        $opened.Dispose()
    }

    Invoke-Installer $Setup "/S /ACCEPTLICENSE=1 /D=$destination"
    if ((Test-Path $oldExe) -or (Test-Path (Join-Path $original 'uninstall.exe'))) {
        throw 'The upgrade left behind the old executable or uninstaller.'
    }
    if (!(Test-OpenWith '.pdf') -or !(Test-OpenWith '.dwg')) {
        throw 'The upgrade lost the association selection from the previous version.'
    }
    if ((Get-ItemPropertyValue $uninstallKey InstallLocation) -ne $destination) {
        throw 'The upgrade registered the wrong installation directory.'
    }
    if ((Test-Path -LiteralPath $oldStartMenuShortcut) -or !(Test-Path -LiteralPath $startMenuShortcut)) {
        throw 'The upgrade did not replace the previous Start menu shortcut.'
    }

    Invoke-Installer $Setup "/S /ACCEPTLICENSE=1 /ASSOCIATE=0 /STARTMENU=0 /DESKTOP=1 /D=$destination"
    Invoke-Installer $Setup "/S /ACCEPTLICENSE=1 /D=$destination"
    if ((Test-OpenWith '.pdf') -or (Test-OpenWith '.dwg')) {
        throw 'File registration was retained after opting out.'
    }
    if ((Test-Path -LiteralPath $startMenuShortcut) -or !(Test-Path -LiteralPath $desktopShortcut)) {
        throw 'The upgrade did not retain the shortcut choices.'
    }
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($desktopShortcut)
    if ($link.TargetPath -ne (Join-Path $destination 'quireloft.exe')) {
        throw 'The desktop shortcut does not point to the installed executable.'
    }
    Invoke-Installer $Setup "/S /ACCEPTLICENSE=1 /ASSOCIATE=1 /STARTMENU=1 /DESKTOP=0 /D=$destination"
    if (!(Test-OpenWith '.pdf') -or !(Test-OpenWith '.dwg')) {
        throw 'The installer could not enable file registration again.'
    }
    $registeredApp = 'HKCU:\Software\Classes\Applications\quireloft.exe'
    if ((Get-ItemPropertyValue $registeredApp FriendlyAppName) -cne '页间 · Quireloft') {
        throw 'NSIS did not preserve the UTF-8 text in the installer script.'
    }
    if (!(Test-Path -LiteralPath $startMenuShortcut) -or (Test-Path -LiteralPath $desktopShortcut)) {
        throw 'Setup did not apply the revised shortcut choices.'
    }
    Invoke-Installer (Join-Path $destination 'uninstall.exe') "/S _?=$destination"
    $after = (Get-Item $pdf -ErrorAction SilentlyContinue)?.GetValue('')
    if ($before -ne $after -or (Test-OpenWith '.pdf') -or (Test-Path $uninstallKey)) {
        throw 'Installation changed the Windows default app or uninstallation left registrations.'
    }
    if ((Test-Path -LiteralPath $startMenuShortcut) -or (Test-Path -LiteralPath $desktopShortcut)) {
        throw 'Uninstallation left a shortcut.'
    }
    if ((Get-Content -LiteralPath $workspace) -ne 'Retain this workspace file') {
        throw 'The workspace file changed during maintenance.'
    }
    Write-Output 'Windows install, upgrade, file registration and workspace retention passed.'
} finally {
    foreach ($dir in @($destination, $original)) {
        $uninstaller = Join-Path $dir 'uninstall.exe'
        if ((Test-Path $uninstaller) -and ((Test-Path (Join-Path $dir 'quireloft.exe')) -or (Test-Path (Join-Path $dir 'quireloft-native.exe')))) {
            Invoke-Installer $uninstaller "/S _?=$dir"
        }
    }
    Remove-Item -LiteralPath $workspace -Force
    Remove-Item -LiteralPath $root -Recurse -Force
}
