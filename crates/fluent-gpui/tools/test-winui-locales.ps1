# Compare built-in control labels with the same WinUI revision used by the template exporters.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$revision = '68e78f2212bfde7eea23c3b069b57ab6d3805852'
$base = "https://raw.githubusercontent.com/microsoft/microsoft-ui-xaml/$revision"
$controls = @{
    TitleBar = @{ toggle_navigation_pane = 'NavigationButtonToggleName' }
    NavigationView = @{
        back = 'NavigationBackButtonName'
        more_navigation_items = 'NavigationOverflowButtonName'
        collapse_navigation = 'NavigationButtonOpenName'
        expand_navigation = 'NavigationButtonClosedName'
    }
    InfoBar = @{
        close = 'InfoBarCloseButtonName'
        information = 'InfoBarIconSeverityInformationalName'
        success = 'InfoBarIconSeveritySuccessName'
        warning = 'InfoBarIconSeverityWarningName'
        error = 'InfoBarIconSeverityErrorName'
    }
}

# Native strings are distributed in Microsoft.ui.xaml.dll.mui. Values verified against
# Windows App Runtime 2.7.2.0, indexed by the symbols from localizedResource.h.
$native = @(
    @{ key = 'minimize'; symbol = 'TEXT_TOOLTIP_MINIMIZE'; id = 5592; en = 'Minimize'; 'pt-BR' = 'Minimizar' }
    @{ key = 'maximize'; symbol = 'TEXT_TOOLTIP_MAXIMIZE'; id = 5593; en = 'Maximize'; 'pt-BR' = 'Maximizar' }
    @{ key = 'close'; symbol = 'TEXT_TOOLTIP_CLOSE'; id = 5594; en = 'Close'; 'pt-BR' = 'Fechar' }
    @{ key = 'restore'; symbol = 'TEXT_TOOLTIP_RESTORE'; id = 5595; en = 'Restore Down'; 'pt-BR' = 'Restaurar Tamanho Original' }
    @{ key = 'clear_text'; symbol = 'UIA_TEXTBOX_DELETE'; id = 5286; en = 'Delete'; 'pt-BR' = 'Excluir' }
    @{ key = 'search'; symbol = 'UIA_AUTOSUGGESTBOX_QUERY'; id = 5331; en = 'Search'; 'pt-BR' = 'Pesquisar' }
)
$custom = @(
    'child_navigation_items', 'collapse_group', 'expand_group', 'scrollable_content',
    'select_an_option', 'ok', 'cancel', 'fluent_desktop_acrylic_menu',
    'fluent_desktop_acrylic_tray_menu', 'fluent_desktop_acrylic_submenu'
)
$expected = @($custom; $native.key; foreach ($control in $controls.Values) { $control.Keys }) |
    Sort-Object -Unique
$header = (Invoke-WebRequest "$base/dxaml/xcp/inc/localizedResource.h").Content
foreach ($entry in $native) {
    if ($header -cnotmatch "(?m)^#define\s+$($entry.symbol)\s+$($entry.id)\b") {
        throw "Check the WinUI string ID for $($entry.symbol)"
    }
}

foreach ($locale in 'en', 'pt-BR') {
    $language = if ($locale -eq 'en') { 'en-us' } else { $locale }
    $labels = Get-Content (Join-Path $PSScriptRoot "../locales/$locale.json") -Raw -Encoding utf8 | ConvertFrom-Json
    $difference = Compare-Object $expected $labels.PSObject.Properties.Name -CaseSensitive
    if ($difference) {
        throw "Review WinUI equivalents for $locale keys: $($difference.InputObject -join ', ')"
    }
    foreach ($control in $controls.Keys) {
        $url = "$base/controls/dev/$control/Strings/$language/Resources.resw"
        $xml = [System.Xml.XmlDocument]::new()
        $xml.XmlResolver = $null
        $xml.Load((Invoke-WebRequest $url).RawContentStream)
        foreach ($key in $controls[$control].Keys) {
            $id = $controls[$control][$key]
            $value = $xml.SelectSingleNode("/root/data[@name='$id']/value").InnerText
            if (!$value -or $labels.$key -cne $value) {
                throw "$locale/$key must match $control/$id ($value)"
            }
        }
    }
    foreach ($entry in $native) {
        if ($labels.($entry.key) -cne $entry[$locale]) {
            throw "$locale/$($entry.key) must match $($entry.symbol) ($($entry[$locale]))"
        }
    }
    Write-Output "WinUI labels match for $locale."
}
