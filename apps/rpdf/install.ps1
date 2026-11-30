# Builds rPDF and installs it for the current user: the program and PDFium go to
# %LOCALAPPDATA%\Programs\rPDF, it gets a Start Menu shortcut, and it joins
# Explorer's "Open with" list for PDFs. Run it again after a change to update
# the installed copy.
#
# Windows lets only you choose the default app for a file type. To open PDFs in
# rPDF by double-clicking them, pick rPDF once under "Open with > Choose another
# app" on any PDF, with "Always" ticked.
#
# -Uninstall removes the program, PDFium, the shortcut and the "Open with" entry.
[CmdletBinding()]
param(
    [switch] $Uninstall,
    [string] $InstallFolder = (Join-Path $env:LOCALAPPDATA 'Programs\rPDF'),
    [string] $ShortcutFolder = [Environment]::GetFolderPath('Programs')
)

$ErrorActionPreference = 'Stop'

$ProgramName = 'rPDF'
# Cargo builds every app in the workspace into the target folder at its root.
$BuiltProgram = Join-Path $PSScriptRoot "..\..\target\release\$ProgramName.exe"
$Pdfium = Join-Path $PSScriptRoot 'pdfium\pdfium.dll'
$InstalledProgram = Join-Path $InstallFolder "$ProgramName.exe"
$InstalledPdfium = Join-Path $InstallFolder 'pdfium.dll'
$Shortcut = Join-Path $ShortcutFolder "$ProgramName.lnk"
$Classes = 'HKCU:\Software\Classes'
$ProgId = 'rPDF.Document'
$ProgIdKey = "$Classes\$ProgId"
$ApplicationKey = "$Classes\Applications\$ProgramName.exe"
$OpenWithKey = "$Classes\.pdf\OpenWithProgids"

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
    & (Join-Path $PSScriptRoot 'get-pdfium.ps1')
}

# An open rPDF locks its program file. It holds a document someone is reading,
# so it is not closed for them.
function Copy-ProgramToInstallFolder {
    $open = Get-Process $ProgramName -ErrorAction Ignore | Where-Object Path -EQ $InstalledProgram
    if ($open) { throw 'rPDF is open. Close it and run this again.' }
    New-Item -ItemType Directory -Force -Path $InstallFolder | Out-Null
    Copy-Item -LiteralPath $BuiltProgram -Destination $InstalledProgram -Force
    Copy-Item -LiteralPath $Pdfium -Destination $InstalledPdfium -Force
}

function Set-StartMenuShortcut {
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($Shortcut)
    $link.TargetPath = $InstalledProgram
    $link.Description = 'PDF viewer with Vim keys'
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
    Set-RegistryValue $ProgIdKey '(default)' 'PDF document'
    Set-RegistryValue "$ProgIdKey\shell\open\command" '(default)' $command
    Set-RegistryValue $ApplicationKey 'FriendlyAppName' $ProgramName
    Set-RegistryValue "$ApplicationKey\shell\open\command" '(default)' $command
    Set-RegistryValue "$ApplicationKey\SupportedTypes" '.pdf' ''
    Set-RegistryValue $OpenWithKey $ProgId ''
}

# Removes only what the install put there, never a whole folder.
function Uninstall-Program {
    Remove-ItemProperty -LiteralPath $OpenWithKey -Name $ProgId -ErrorAction Ignore
    Remove-Item -LiteralPath $ProgIdKey, $ApplicationKey -Recurse -ErrorAction Ignore
    Remove-Item -LiteralPath $Shortcut, $InstalledProgram, $InstalledPdfium -ErrorAction Ignore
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
'To open PDFs with it by default: right-click a PDF > Open with > Choose another app > rPDF > Always.'
