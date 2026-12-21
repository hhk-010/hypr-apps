# Builds rTasks and installs it for the current user: the program goes to
# %LOCALAPPDATA%\Programs\rTasks, with Start Menu shortcuts for rTasks and for
# "New task" (rTasks --add). Run it again after a change to update the
# installed copy.
#
# rTasks reads the Todoist token through Bitwarden's command line tool; the
# install says so when bw is missing, and installs rTasks all the same.
#
# -Uninstall removes the program and the shortcuts.
[CmdletBinding()]
param(
    [switch] $Uninstall,
    [string] $InstallFolder = (Join-Path $env:LOCALAPPDATA 'Programs\rTasks'),
    [string] $ShortcutFolder = [Environment]::GetFolderPath('Programs')
)

$ErrorActionPreference = 'Stop'

$ProgramName = 'rTasks'
# Cargo builds every app in the workspace into the target folder at its root.
$BuiltProgram = Join-Path $PSScriptRoot "..\..\target\release\$ProgramName.exe"
$InstalledProgram = Join-Path $InstallFolder "$ProgramName.exe"
$Shortcut = Join-Path $ShortcutFolder "$ProgramName.lnk"
$AddShortcut = Join-Path $ShortcutFolder 'New task.lnk'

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

# An open rTasks locks its program file. It may be in the middle of a change
# to Todoist, so it is not closed for you.
function Copy-ProgramToInstallFolder {
    $open = Get-Process $ProgramName -ErrorAction Ignore | Where-Object Path -EQ $InstalledProgram
    if ($open) { throw 'rTasks is open. Close it and run this again.' }
    New-Item -ItemType Directory -Force -Path $InstallFolder | Out-Null
    Copy-Item -LiteralPath $BuiltProgram -Destination $InstalledProgram -Force
}

function Set-StartMenuShortcut([string] $Path, [string] $Arguments, [string] $Description) {
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($Path)
    $link.TargetPath = $InstalledProgram
    $link.Arguments = $Arguments
    $link.Description = $Description
    $link.Save()
}

# Removes only what the install put there, never a whole folder.
function Uninstall-Program {
    Remove-Item -LiteralPath $Shortcut, $AddShortcut, $InstalledProgram -ErrorAction Ignore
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
Set-StartMenuShortcut $Shortcut '' "Todoist's lists and tasks with Vim keys"
Set-StartMenuShortcut $AddShortcut '--add' "Add a task to Todoist in Quick Add's words"
"Installed $InstalledProgram"
if (-not (Get-Command bw -ErrorAction Ignore)) {
    Write-Warning "Bitwarden's command line tool (bw) was not found: rTasks reads the Todoist token with it."
}
