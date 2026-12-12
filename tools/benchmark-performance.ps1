[CmdletBinding()]
param(
    [ValidateRange(1, 30)][int] $Runs = 7,
    [Parameter(Mandatory)][string] $Output,
    [switch] $ReadHardware
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
Push-Location (Join-Path $PSScriptRoot '..')
try {
    $rows = [System.Collections.Generic.List[object]]::new()
    function Add-Sample($Case, $Value) {
        $rows.Add([pscustomobject]@{ case = $Case; microseconds = [long]$Value })
    }
    function Run-Benchmark($Filter) {
        $log = & cargo test --locked --offline --release --bin displayrig $Filter -- --ignored --exact --nocapture 2>&1
        if ($LASTEXITCODE -ne 0) { throw ($log | Out-String) }
        $log | ForEach-Object { "$_" }
    }

    for ($i = 0; $i -lt $Runs; $i++) {
        Run-Benchmark 'app::performance::windows_and_pages' | ForEach-Object {
            if ($_ -match 'ui_sample_us (\S+) (\d+)') {
                Add-Sample $Matches[1] $Matches[2]
            }
        }
        Run-Benchmark 'popover::frame_benchmark' | ForEach-Object {
            if ($_ -match 'fixture_us (\d+ ){7}\d+') {
                $v = ($Matches[0] -split ' ')[1..8]
                $names = @('popover_headless_start', 'popover_renderer_start', 'popover_create',
                    'popover_redraw', 'popover_reuse', 'popover_reused_draw')
                for ($j = 0; $j -lt $names.Length; $j++) {
                    Add-Sample $names[$j] $v[$j + 2]
                }
            }
        }
    }

    Run-Benchmark 'app::performance::queues' | ForEach-Object {
        if ($_ -match 'profile_ack_us (\d+)') {
            Add-Sample 'sim_profile_ack' $Matches[1]
        }
        if ($_ -match 'queue_us (\d+ ){8}\d+') {
            $v = ($Matches[0] -split ' ')[1..9]
            $names = @('sim_tray_scan', 'sim_brightness_input', 'sim_brightness_burst', $null,
                'sim_brightness_retry', 'sim_brightness_readback', 'sim_profile_prepare_1000',
                'sim_profile_switch', 'sim_profile_switch_full')
            for ($j = 0; $j -lt $names.Length; $j++) {
                if ($names[$j]) { Add-Sample $names[$j] $v[$j] }
            }
        }
    }
    if ($ReadHardware) {
        Run-Benchmark 'displays::scan_bench::scan_read_only' | Out-Host
    }
    $required = @('main_window', 'shortcuts_page', 'settings_page', 'home_page', 'profile_picker',
        'profile_confirmation', 'popover_create', 'popover_reuse', 'sim_brightness_burst', 'sim_profile_switch')
    foreach ($case in $required) {
        if ($rows.case -notcontains $case) { throw "Missing benchmark samples for $case" }
    }

    $rows | Export-Csv -LiteralPath $Output -NoTypeInformation -Encoding UTF8
    $rows | Group-Object case | ForEach-Object {
        $v = @($_.Group.microseconds | Sort-Object)
        [pscustomobject]@{
            case = $_.Name
            samples = $v.Count
            median_ms = ($v[[Math]::Floor(($v.Count - 1) / 2)] + $v[[Math]::Floor($v.Count / 2)]) / 2000
            p95_ms = $v[[Math]::Ceiling(0.95 * $v.Count) - 1] / 1000
        }
    } | Format-Table -AutoSize
} finally {
    Pop-Location
}
