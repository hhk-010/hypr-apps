# Builds rLauncher and installs it for the current user: the program goes to
# %LOCALAPPDATA%\Programs\rLauncher, gets a Start Menu shortcut, and is started
# in the background. Run it again after a change to update the installed copy.
#
# -Uninstall removes the program, the shortcut and the sign-in entry. The config
# and the clipboard history are kept.
[CmdletBinding()]
param(
    [switch] $Uninstall,
    [string] $InstallFolder = (Join-Path $env:LOCALAPPDATA 'Programs\rLauncher'),
    [string] $ShortcutFolder = [Environment]::GetFolderPath('Programs')
)

$ErrorActionPreference = 'Stop'

$ProgramName = 'rLauncher'
# Cargo builds every app in the workspace into the target folder at its root.
$BuiltProgram = Join-Path $PSScriptRoot "..\..\target\release\$ProgramName.exe"
$InstalledProgram = Join-Path $InstallFolder "$ProgramName.exe"
$Shortcut = Join-Path $ShortcutFolder "$ProgramName.lnk"
$RunKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$SecondsToWaitForExit = 10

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
}

# A running copy locks its program file, so it must stop before that file is
# rebuilt, replaced or removed.
function Stop-RunningCopy {
    $program = $InstalledProgram, $BuiltProgram | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    if (-not $program) { return }
    Start-Process -FilePath $program -ArgumentList '--quit' -Wait
    Get-Process $ProgramName -ErrorAction Ignore | Wait-Process -Timeout $SecondsToWaitForExit
}

function Copy-ProgramToInstallFolder {
    New-Item -ItemType Directory -Force -Path $InstallFolder | Out-Null
    Copy-Item -LiteralPath $BuiltProgram -Destination $InstalledProgram -Force
}

# The shortcut lists rLauncher in the Start Menu, for starting it by hand.
function Set-StartMenuShortcut {
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($Shortcut)
    $link.TargetPath = $InstalledProgram
    $link.Description = 'Keyboard launcher for apps, files and clipboard history'
    $link.Save()
}

# Also runs after a failed build, so a broken change never leaves the launcher off.
function Start-InstalledCopy {
    if (-not (Test-Path -LiteralPath $InstalledProgram)) { return }
    Start-Process -FilePath $InstalledProgram -ArgumentList '--background'
}

function Install-Program {
    Stop-RunningCopy
    try {
        Build-Program
        Copy-ProgramToInstallFolder
        Set-StartMenuShortcut
    } finally {
        Start-InstalledCopy
    }
}

# Removes only what the install put there, never a whole folder.
function Uninstall-Program {
    Stop-RunningCopy
    Remove-ItemProperty -Path $RunKey -Name $ProgramName -ErrorAction Ignore
    Remove-Item -LiteralPath $Shortcut -ErrorAction Ignore
    Remove-Item -LiteralPath $InstalledProgram -ErrorAction Ignore
    $isEmpty = -not (Get-ChildItem -LiteralPath $InstallFolder -Force -ErrorAction Ignore)
    if ($isEmpty) { Remove-Item -LiteralPath $InstallFolder -ErrorAction Ignore }
}

if ($Uninstall) {
    Uninstall-Program
    "Removed $ProgramName. Your config and clipboard history are still in:"
    "  $(Join-Path $env:APPDATA $ProgramName)"
    "  $(Join-Path $env:LOCALAPPDATA $ProgramName)"
    return
}

Install-Program
"Installed and started $InstalledProgram"
"Config: $(Join-Path $env:APPDATA $ProgramName)\config.toml"
