[CmdletBinding()]
param([switch]$Check, [string]$SourceDir)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/winui-xaml.ps1"
$revision = '68e78f2212bfde7eea23c3b069b57ab6d3805852'
$base = "https://raw.githubusercontent.com/microsoft/microsoft-ui-xaml/$revision/controls/dev/ProgressBar"
$path = if ($SourceDir) { Join-Path $SourceDir 'ProgressBar.xaml' }
$doc = Read-WinUiXaml "$base/ProgressBar.xaml" $path
$cpp = if ($SourceDir) { Get-Content (Join-Path $SourceDir 'ProgressBar.cpp') -Raw } else {
    [Text.Encoding]::UTF8.GetString((Invoke-WebRequest "$base/ProgressBar.cpp").RawContentStream.ToArray())
}
$state = One ($doc.SelectNodes('//*[local-name()="VisualState"]') | Where-Object {
    $_.GetAttribute('Name',$WinUiXamlNamespace) -ceq 'Indeterminate'
}) 'Indeterminate state'
$tracks = $state.SelectNodes('./*[local-name()="Storyboard" and @RepeatBehavior="Forever"]/*[local-name()="DoubleAnimationUsingKeyFrames"]')
if ($tracks.Count -ne 2) { throw 'Expected two repeating progress tracks' }
function Read-Multiplier($pattern) {
    if ($cpp -cnotmatch "$pattern\s*\*\s*(-?\d+(?:\.\d+)?)") { throw "Missing progress multiplier: $pattern" }
    Dip $Matches[1]
}
function Read-Seconds($frame) {
    Dip ($frame.GetAttribute('KeyTime') -replace '^0:0:', '')
}
$lines = @("// Generated from microsoft/microsoft-ui-xaml $revision, ProgressBar.xaml and ProgressBar.cpp.",
    '// Width, start and end offsets in indicator widths, start and end times, easing.',
    'pub(crate) const TRACKS: [(f32, f32, f32, f32, f32, [f32; 4]); 2] = [')
foreach ($suffix in '', '2') {
    $track = One ($tracks | Where-Object { $_.GetAttribute('Storyboard.TargetName') -ceq "IndeterminateProgressBarIndicator$suffix" }) 'progress indicator'
    $spline = One ($track.SelectNodes('./*[local-name()="SplineDoubleKeyFrame"]')) 'progress keyframe'
    $start = Read-Seconds $spline.PreviousSibling
    $end = Read-Seconds $spline
    $cycle = Read-Seconds $track.LastChild
    $curve = ($spline.GetAttribute('KeySpline').Split(',') | ForEach-Object { Dip $_.Trim() }) -join ', '
    $width = Read-Multiplier "indeterminateProgressBarIndicatorWidth$suffix = width"
    $a = Read-Multiplier "Container$($suffix)AnimationStartPosition\(indeterminateProgressBarIndicatorWidth$suffix"
    $b = Read-Multiplier "Container$($suffix)AnimationEndPosition\(indeterminateProgressBarIndicatorWidth$suffix"
    $lines += "($width, $a, $b, $start, $end, [$curve]),"
}
$lines += '];', "pub(crate) const CYCLE: f32 = $cycle;"
Write-WinUiRust $lines (Join-Path $PSScriptRoot '../src/generated/progress.rs') $Check.IsPresent
