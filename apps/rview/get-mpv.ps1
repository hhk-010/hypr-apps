# Downloads libmpv, the library rView plays videos with, into .\mpv. A
# development build and the tests load it from there, and install.ps1 copies it
# next to the installed program. Pictures need nothing from it.
#
# The build is shinchiro's mpv-winbuild-cmake, which mpv's own site points to
# for Windows, fetched from its SourceForge mirror. It is pinned to one build
# and the download is checked against a known hash before anything in it is
# used. Running it again does nothing once that build is in place.
#
# The archive is 7-Zip. Windows' own tar reads it where its libarchive was built
# with LZMA; otherwise 7-Zip unpacks it, if it is installed.
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$Build = '20261108-git-55d3feb45c'
$Url = "https://downloads.sourceforge.net/project/mpv-player-windows/libmpv/mpv-dev-x86_64-$Build.7z"
$Sha256 = '7C147CB7CEABA717414E782EF4398DE728F679DB6E86DAAA8AEB175670CB7994'
$Folder = Join-Path $PSScriptRoot 'mpv'
$Library = Join-Path $Folder 'libmpv-2.dll'
$VersionFile = Join-Path $Folder 'VERSION'

function Test-PinnedBuild {
    (Test-Path -LiteralPath $Library) -and (Test-Path -LiteralPath $VersionFile) -and
        ((Get-Content -LiteralPath $VersionFile) -contains "BUILD=$Build")
}

# Windows' own tar first: a GNU tar from Git Bash reads C: as a remote host.
function Expand-Library([string] $Archive, [string] $Into) {
    & (Join-Path $env:SystemRoot 'System32\tar.exe') -xf $Archive -C $Into libmpv-2.dll 2>$null
    if ($LASTEXITCODE -eq 0 -and (Test-Path -LiteralPath (Join-Path $Into 'libmpv-2.dll'))) { return }
    $sevenZip = @(
        (Get-Command 7z -ErrorAction Ignore).Source,
        (Join-Path $env:ProgramFiles '7-Zip\7z.exe')
    ) | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
    if (-not $sevenZip) {
        throw 'Windows'' tar could not unpack libmpv. Install 7-Zip (winget install 7zip.7zip) and run this again.'
    }
    & $sevenZip e $Archive "-o$Into" libmpv-2.dll -y | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Unpacking libmpv failed.' }
}

if (Test-PinnedBuild) {
    "libmpv $Build is already in $Folder"
    return
}

$download = Join-Path ([IO.Path]::GetTempPath()) "rview-mpv-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $download | Out-Null
try {
    $archive = Join-Path $download 'mpv-dev.7z'
    # SourceForge sends a browser a page that starts the download after a wait,
    # and PowerShell names itself as one; a plain download client gets the file.
    Invoke-WebRequest -Uri $Url -OutFile $archive -UseBasicParsing -UserAgent 'Wget'
    $hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash
    if ($hash -ne $Sha256) { throw "The libmpv download has hash $hash, not the expected one, so it was not used." }
    Expand-Library $archive $download
    New-Item -ItemType Directory -Force -Path $Folder | Out-Null
    Copy-Item -LiteralPath (Join-Path $download 'libmpv-2.dll') -Destination $Folder -Force
    Set-Content -LiteralPath $VersionFile -Value "BUILD=$Build"
} finally {
    Remove-Item -LiteralPath $download -Recurse -Force -ErrorAction Ignore
}
"libmpv $Build is now in $Folder"
