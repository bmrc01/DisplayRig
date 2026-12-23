[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Tag,
    [Parameter(Mandatory)][string]$Directory
)

$ErrorActionPreference = 'Stop'
if ($Tag -cnotmatch '\Av[0-9]+\.[0-9]+\.[0-9]+\z') { throw 'Expected vMAJOR.MINOR.PATCH.' }
$version = $Tag.Substring(1)
$file = Get-Item -LiteralPath (Join-Path $Directory "DisplayRig-$version-x64.msix")
$zip = [IO.Compression.ZipFile]::OpenRead($file.FullName)
$temp = [IO.Path]::GetTempFileName()
try {
    $reader = [IO.StreamReader]::new($zip.GetEntry('AppxManifest.xml').Open())
    try { [xml]$manifest = $reader.ReadToEnd() } finally { $reader.Dispose() }
    $identity = $manifest.Package.Identity
    if ($identity.Name -cne 'bmrc.DisplayRig' -or
        $identity.Publisher -cne 'CN=8924CEA3-BFB8-4D62-9717-563BF0FCEBE9' -or
        $identity.ProcessorArchitecture -cne 'x64' -or
        $identity.Version -cne "$version.0" -or
        $manifest.Package.Applications.Application.Executable -cne 'displayrig.exe') {
        throw 'Unexpected DisplayRig Store manifest.'
    }

    [IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry('displayrig.exe'), $temp, $true)
    if ([Diagnostics.FileVersionInfo]::GetVersionInfo($temp).ProductVersion -cne $version) {
        throw 'Packaged executable version does not match the tag.'
    }
    $stream = [IO.File]::OpenRead($temp)
    try {
        $pe = [Reflection.PortableExecutable.PEReader]::new($stream)
        if ($pe.PEHeaders.CoffHeader.Machine -ne 'Amd64') { throw 'Expected an x64 executable.' }
    } finally {
        if ($pe) { $pe.Dispose() }
        $stream.Dispose()
    }
} finally {
    $zip.Dispose()
    Remove-Item -LiteralPath $temp
}
Write-Host "$($identity.Name) $($identity.Publisher) $($identity.Version) $($identity.ProcessorArchitecture)"
Write-Host "Verified $($file.Name) SHA256 $((Get-FileHash -LiteralPath $file.FullName).Hash)"
