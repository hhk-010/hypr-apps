# Downloads PDFium, the library rPDF draws pages with, into .\pdfium. A
# development build and the tests load it from there, and install.ps1 copies it
# next to the installed program.
#
# The build is pinned to the one the pdfium-render version in Cargo.toml was
# written for (its `pdfium_8125` feature), and the download is checked against
# a known hash before anything in it is used. Running it again does nothing
# once that build is in place.
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$Build = '8125'
$Url = "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F$Build/pdfium-win-x64.tgz"
$Sha256 = '9A964261760CFF52570AABF038AB346D3A5034DD8B30D0D5FE8861235D356B8B'
$Folder = Join-Path $PSScriptRoot 'pdfium'
$Library = Join-Path $Folder 'pdfium.dll'
$VersionFile = Join-Path $Folder 'VERSION'

function Test-PinnedBuild {
    (Test-Path -LiteralPath $Library) -and (Test-Path -LiteralPath $VersionFile) -and
        ((Get-Content -LiteralPath $VersionFile) -contains "BUILD=$Build")
}

if (Test-PinnedBuild) {
    "PDFium $Build is already in $Folder"
    return
}

$download = Join-Path ([IO.Path]::GetTempPath()) "rpdf-pdfium-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $download | Out-Null
try {
    $archive = Join-Path $download 'pdfium-win-x64.tgz'
    Invoke-WebRequest -Uri $Url -OutFile $archive -UseBasicParsing
    $hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash
    if ($hash -ne $Sha256) { throw "The PDFium download has hash $hash, not the expected one, so it was not used." }
    # Windows' own tar: a GNU tar from Git Bash reads C: as a remote host.
    & (Join-Path $env:SystemRoot 'System32\tar.exe') -xzf $archive -C $download bin/pdfium.dll VERSION LICENSE
    if ($LASTEXITCODE -ne 0) { throw 'Unpacking PDFium failed.' }
    New-Item -ItemType Directory -Force -Path $Folder | Out-Null
    $unpacked = 'bin\pdfium.dll', 'VERSION', 'LICENSE' | ForEach-Object { Join-Path $download $_ }
    Copy-Item -LiteralPath $unpacked -Destination $Folder -Force
} finally {
    Remove-Item -LiteralPath $download -Recurse -Force -ErrorAction Ignore
}
"PDFium $Build is now in $Folder"
