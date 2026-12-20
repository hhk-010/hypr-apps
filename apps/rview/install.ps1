# Builds rView and installs it for the current user: the program and libmpv go
# to %LOCALAPPDATA%\Programs\rView, it gets a Start Menu shortcut, and it joins
# Explorer's "Open with" list for the pictures and videos it shows. Run it again
# after a change to update the installed copy.
#
# Windows lets only you choose the default app for a file type. To open a kind
# of file in rView by double-clicking it, pick rView once under "Open with >
# Choose another app" on one such file, with "Always" ticked.
#
# -Uninstall removes the program, libmpv, the shortcut and the "Open with" entries.
[CmdletBinding()]
param(
    [switch] $Uninstall,
    [string] $InstallFolder = (Join-Path $env:LOCALAPPDATA 'Programs\rView'),
    [string] $ShortcutFolder = [Environment]::GetFolderPath('Programs')
)

$ErrorActionPreference = 'Stop'

$ProgramName = 'rView'
# Cargo builds every app in the workspace into the target folder at its root.
$BuiltProgram = Join-Path $PSScriptRoot "..\..\target\release\$ProgramName.exe"
$Mpv = Join-Path $PSScriptRoot 'mpv\libmpv-2.dll'
$InstalledProgram = Join-Path $InstallFolder "$ProgramName.exe"
$InstalledMpv = Join-Path $InstallFolder 'libmpv-2.dll'
$Shortcut = Join-Path $ShortcutFolder "$ProgramName.lnk"
$Classes = 'HKCU:\Software\Classes'
$ProgId = 'rView.File'
$ProgIdKey = "$Classes\$ProgId"
$ApplicationKey = "$Classes\Applications\$ProgramName.exe"
# The same lists as PICTURES and VIDEOS in src/folder.rs.
$Extensions = @(
    'bmp', 'gif', 'ico', 'jfif', 'jpe', 'jpeg', 'jpg', 'pbm', 'pgm', 'png', 'pnm', 'ppm', 'qoi', 'tga', 'tif',
    'tiff', 'webp',
    '3gp', 'avi', 'flv', 'm2ts', 'm4v', 'mkv', 'mov', 'mp4', 'mpeg', 'mpg', 'mts', 'ogv', 'ts', 'webm', 'wmv'
)

# A terminal opened before Rust was installed does not have cargo on its PATH.
function Find-Cargo {
    $onPath = Get-Command cargo -ErrorAction Ignore
    if ($onPath) { return $onPath.Source }
    $inRustFolder = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
    if (Test-Path -LiteralPath $inRustFolder) { return $inRustFolder }
    throw 'cargo was not found. Install Rust from https://rustup.rs and run this again.'
}

function Build-Program {
    & (Find-Cargo) build --release --manifest-path (Join-Path $PSScriptRoot 'Cargo.toml')
    if ($LASTEXITCODE -ne 0) { throw 'The build failed, so the installed copy was left as it was.' }
    & (Join-Path $PSScriptRoot 'get-mpv.ps1')
}

# An open rView locks its program file, and libmpv with it. It may be playing
# something, so it is not closed for you.
function Copy-ProgramToInstallFolder {
    $open = Get-Process $ProgramName -ErrorAction Ignore | Where-Object Path -EQ $InstalledProgram
    if ($open) { throw 'rView is open. Close it and run this again.' }
    New-Item -ItemType Directory -Force -Path $InstallFolder | Out-Null
    Copy-Item -LiteralPath $BuiltProgram -Destination $InstalledProgram -Force
    Copy-Item -LiteralPath $Mpv -Destination $InstalledMpv -Force
}

function Set-StartMenuShortcut {
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($Shortcut)
    $link.TargetPath = $InstalledProgram
    $link.Description = 'Picture and video viewer with Vim keys'
    $link.Save()
}

# Creates a key only when it is missing: New-Item -Force on an existing
# registry key would wipe what other programs keep in it.
function Set-RegistryValue([string] $Key, [string] $Name, [string] $Value) {
    if (-not (Test-Path -LiteralPath $Key)) { New-Item -Path $Key -Force | Out-Null }
    if ($Name -eq '(default)') {
        Set-Item -LiteralPath $Key -Value $Value
    } else {
        New-ItemProperty -LiteralPath $Key -Name $Name -Value $Value -PropertyType String -Force | Out-Null
    }
}

function Register-OpenWith {
    $command = "`"$InstalledProgram`" `"%1`""
    Set-RegistryValue $ProgIdKey '(default)' 'Picture or video'
    Set-RegistryValue "$ProgIdKey\shell\open\command" '(default)' $command
    Set-RegistryValue $ApplicationKey 'FriendlyAppName' $ProgramName
    Set-RegistryValue "$ApplicationKey\shell\open\command" '(default)' $command
    foreach ($extension in $Extensions) {
        Set-RegistryValue "$ApplicationKey\SupportedTypes" ".$extension" ''
        Set-RegistryValue "$Classes\.$extension\OpenWithProgids" $ProgId ''
    }
}

# Removes only what the install put there, never a whole folder.
function Uninstall-Program {
    foreach ($extension in $Extensions) {
        Remove-ItemProperty -LiteralPath "$Classes\.$extension\OpenWithProgids" -Name $ProgId -ErrorAction Ignore
    }
    Remove-Item -LiteralPath $ProgIdKey, $ApplicationKey -Recurse -ErrorAction Ignore
    Remove-Item -LiteralPath $Shortcut, $InstalledProgram, $InstalledMpv -ErrorAction Ignore
    $isEmpty = -not (Get-ChildItem -LiteralPath $InstallFolder -Force -ErrorAction Ignore)
    if ($isEmpty) { Remove-Item -LiteralPath $InstallFolder -ErrorAction Ignore }
}

if ($Uninstall) {
    Uninstall-Program
    "Removed $ProgramName."
    return
}

Build-Program
Copy-ProgramToInstallFolder
Set-StartMenuShortcut
Register-OpenWith
"Installed $InstalledProgram"
'To open a kind of file with it by default: right-click one > Open with > Choose another app > rView > Always.'
