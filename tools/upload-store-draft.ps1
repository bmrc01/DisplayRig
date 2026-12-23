# Run only after verifying the artifact on the protected GitHub runner.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if ($env:PRODUCT_ID -cne '9P0VGMPCNXVK' -or !$env:SELLER_ID -or
    !$env:CLIENT_SECRET -or !$env:CLIENT_ID -or $env:TENANT_ID -notmatch '^[a-z0-9.-]+$' -or
    $env:RELEASE_TAG -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+$') {
    throw 'Invalid Store configuration or release tag.'
}
$file = Get-Item -LiteralPath "submission/DisplayRig-$($env:RELEASE_TAG.Substring(1))-x64.msix"

msstore reconfigure --tenantId $env:TENANT_ID --sellerId $env:SELLER_ID --clientId $env:CLIENT_ID --clientSecret $env:CLIENT_SECRET

# CLI 0.4.5 can delete an existing submission even with --noCommit.
# Check immediately before publish. Avoid concurrent edits in Partner Center.
$outputLines = @(msstore apps get $env:PRODUCT_ID)
# v0.4.5 writes indented JSON to stdout, possibly preceded by progress text.
$start = [Array]::IndexOf($outputLines, '{')
$end = [Array]::LastIndexOf($outputLines, '}')
if ($start -lt 0 -or $end -le $start) { throw 'Expected application JSON from msstore apps get.' }
try {
    $app = ConvertFrom-Json -InputObject ($outputLines[$start..$end] -join "`n")
} catch { throw 'Invalid application JSON from msstore apps get.' }
if ($app.id -ne $env:PRODUCT_ID -or $app.packageIdentityName -cne 'bmrc.DisplayRig' -or
    !$app.lastPublishedApplicationSubmission.id -or
    !$app.PSObject.Properties['PendingApplicationSubmission']) {
    throw 'Expected the published DisplayRig product.'
}
if ($null -ne $app.pendingApplicationSubmission) {
    throw 'Pending submission found. Review it in Partner Center before retrying.'
}
Write-Host 'Verified DisplayRig access. No pending submission.'
# The CLI can include signed upload URLs in error messages. Keep raw output off CI logs.
try {
    $result = msstore publish $file.FullName --appId $env:PRODUCT_ID --noCommit 2>&1
} catch {
    throw 'Store draft upload failed. Inspect Partner Center before retrying.'
}
Write-Host 'Microsoft Store CLI completed the draft upload without committing.'
