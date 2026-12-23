# Run only after verifying the artifact on the protected GitHub runner.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if ($env:PRODUCT_ID -cne '9P0VGMPCNXVK' -or !$env:SELLER_ID -or
    !$env:CLIENT_SECRET -or !$env:CLIENT_ID -or $env:TENANT_ID -notmatch '^[a-z0-9.-]+$' -or
    $env:RELEASE_TAG -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+$') {
    throw 'Invalid Store configuration or release tag.'
}
$file = Get-Item -LiteralPath "submission/DisplayRig-$($env:RELEASE_TAG.Substring(1))-x64.msix"
$api = 'https://manage.devcenter.microsoft.com'
try {
    $auth = Invoke-RestMethod -Method Post -MaximumRedirection 0 -Uri "https://login.microsoftonline.com/$env:TENANT_ID/oauth2/v2.0/token" -Body @{
        grant_type = 'client_credentials'
        client_id = $env:CLIENT_ID
        client_secret = $env:CLIENT_SECRET
        scope = "$api/.default"
    }
    if (!$auth.access_token) { throw }
} catch { throw 'Store authentication failed.' }

msstore reconfigure --tenantId $env:TENANT_ID --sellerId $env:SELLER_ID --clientId $env:CLIENT_ID --clientSecret $env:CLIENT_SECRET

# CLI 0.4.5 can delete an existing submission even with --noCommit.
# Check immediately before publish. Avoid concurrent edits in Partner Center.
try {
    $app = Invoke-RestMethod -MaximumRedirection 0 -Uri "$api/v1.0/my/applications/$env:PRODUCT_ID" -Headers @{
        Authorization = "Bearer $($auth.access_token)"
    }
} catch { throw 'Store application lookup failed.' }
if ($app.id -ne $env:PRODUCT_ID -or $app.packageIdentityName -cne 'bmrc.DisplayRig' -or
    !$app.lastPublishedApplicationSubmission.id) {
    throw 'Expected the published DisplayRig product.'
}
if ($null -ne $app.pendingApplicationSubmission) {
    throw 'Pending submission found. Review it in Partner Center before retrying.'
}
msstore publish $file.FullName --appId $env:PRODUCT_ID --noCommit
