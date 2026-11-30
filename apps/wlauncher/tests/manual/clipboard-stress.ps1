# Copies to the clipboard over and over while wLauncher runs, at several speeds,
# and counts the copies that fail. Expect none.
#
# wLauncher once read the clipboard the moment it changed. Programs that copy in
# two steps, as PowerShell and every .NET program do, then failed with
# "Requested Clipboard operation did not succeed". The watcher now waits for
# the clipboard to settle; this script is the check that it still does.
#
# Run from Windows PowerShell or pwsh with wLauncher started. It replaces what is
# on the clipboard.
param(
    [int] $CopiesPerRound = 30,
    [int[]] $GapsInMilliseconds = @(200, 30, 100, 400, 160, 0)
)

if (-not (Get-Process wLauncher -ErrorAction SilentlyContinue)) {
    Write-Warning 'wLauncher is not running, so this would prove nothing. Start it first.'
    return
}

$failedInTotal = 0
foreach ($gap in $GapsInMilliseconds) {
    $failed = 0
    foreach ($copy in 1..$CopiesPerRound) {
        try { Set-Clipboard -Value "wLauncher stress, gap $gap ms, copy $copy" -ErrorAction Stop }
        catch { $failed++ }
        Start-Sleep -Milliseconds $gap
    }
    $failedInTotal += $failed
    '{0,4} ms between copies: {1} of {2} failed' -f $gap, $failed, $CopiesPerRound
}

if ($failedInTotal -eq 0) { 'PASS: every copy succeeded' } else { "FAIL: $failedInTotal copies failed" }
