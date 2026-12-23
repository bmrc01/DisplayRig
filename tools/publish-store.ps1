# Run only after verifying the artifact on the protected GitHub runner.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$action = if ($env:STORE_ACTION) { $env:STORE_ACTION } else { 'publish' }
if ($action -notin 'publish', 'commit_draft', 'draft_only', 'verify_only') {
    throw "Unsupported STORE_ACTION '$action'."
}
if ($env:PRODUCT_ID -cne '9P0VGMPCNXVK' -or !$env:SELLER_ID -or
    !$env:CLIENT_SECRET -or !$env:CLIENT_ID -or $env:TENANT_ID -notmatch '^[a-z0-9.-]+$' -or
    $env:RELEASE_TAG -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+$') {
    throw 'Invalid Store configuration or release tag.'
}
$file = Get-Item -LiteralPath "submission/DisplayRig-$($env:RELEASE_TAG.Substring(1))-x64.msix"

function Write-SanitizedLines([object[]]$Output) {
    foreach ($item in $Output) {
        $line = "$item"
        $line = [regex]::Replace($line, 'https://[^\s"''<>]*blob\.core\.windows\.net[^\s"''<>]*', '<redacted-blob-url>')
        $line = [regex]::Replace($line, '([?&](?:sig|se|sp|sv|sr)=)[^&\s"''<>]+', '$1<redacted>')
        if ($line.Trim()) { Write-Host $line }
    }
}

function Invoke-StoreCli([string[]]$Arguments) {
    $prevEap = $ErrorActionPreference
    $prevNative = $PSNativeCommandUseErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $PSNativeCommandUseErrorActionPreference = $false
    try {
        $output = & msstore @Arguments 2>&1
        $exitCode = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prevEap
        $PSNativeCommandUseErrorActionPreference = $prevNative
    }
    Write-SanitizedLines $output
    if ($exitCode -ne 0) {
        throw "msstore $($Arguments[0]) failed with exit code $exitCode."
    }
}

function Read-StoreJson([string[]]$Lines) {
    # CLI 0.4.5 emits pretty JSON after progress text. Never log signed URLs.
    $start = [Array]::IndexOf($Lines, '{')
    $end = [Array]::LastIndexOf($Lines, '}')
    if ($start -lt 0 -or $end -le $start) { throw 'Expected JSON from the Store CLI.' }
    try {
        ConvertFrom-Json -InputObject ($Lines[$start..$end] -join "`n")
    } catch { throw 'Invalid Store CLI response.' }
}

function Get-StoreSubmission {
    Read-StoreJson @(msstore submission get $env:PRODUCT_ID 2>$null)
}

function Test-StoreDraft {
    $draft = Get-StoreSubmission
    if ($draft.Status -ne 'PendingCommit') { throw "Expected a PendingCommit draft, found '$($draft.Status)'." }
    $packages = @($draft.ApplicationPackages | Where-Object FileStatus -ne 'PendingDelete')
    if ($packages.Count -ne 1 -or $packages[0].FileName -cne $file.Name -or
        $packages[0].FileStatus -notin 'PendingUpload', 'Uploaded') {
        throw 'Draft packages do not match the verified release artifact.'
    }
    Write-Host "Store API confirmed $($file.Name) in PendingCommit draft ($($packages[0].FileStatus))."
}

function Test-StoreCommitted {
    $submission = Get-StoreSubmission
    if ($submission.Status -in 'PendingCommit', 'CommitFailed') {
        throw "Store submission did not reach certification (Status='$($submission.Status)')."
    }
    $packages = @($submission.ApplicationPackages | Where-Object FileStatus -ne 'PendingDelete')
    $summary = ($packages | ForEach-Object { "$($_.FileName) ($($_.Version)/$($_.FileStatus))" }) -join ', '
    Write-Host "Store submission committed: Status=$($submission.Status); Packages=[$summary]"
}

msstore reconfigure --tenantId $env:TENANT_ID --sellerId $env:SELLER_ID --clientId $env:CLIENT_ID --clientSecret $env:CLIENT_SECRET

# CLI 0.4.5 can delete an existing submission when publishing a new one.
# Always inspect the app state first so we never discard an unexpected pending submission.
$app = Read-StoreJson @(msstore apps get $env:PRODUCT_ID)
if ($app.id -ne $env:PRODUCT_ID -or $app.packageIdentityName -cne 'bmrc.DisplayRig' -or
    !$app.lastPublishedApplicationSubmission.id -or
    !$app.PSObject.Properties['PendingApplicationSubmission']) {
    throw 'Expected the published DisplayRig product.'
}

switch ($action) {
    'verify_only' {
        if (!$app.PendingApplicationSubmission.Id) { throw 'No pending submission to verify.' }
        $submission = Get-StoreSubmission
        if ($submission.Status -eq 'PendingCommit') {
            Test-StoreDraft
        } else {
            Test-StoreCommitted
        }
        return
    }
    'commit_draft' {
        if (!$app.PendingApplicationSubmission.Id) { throw 'No pending draft to commit.' }
        Test-StoreDraft
        Write-Host "Committing existing Store draft for $($file.Name)..."
        Invoke-StoreCli @('submission', 'publish', $env:PRODUCT_ID)
        Invoke-StoreCli @('submission', 'poll', $env:PRODUCT_ID)
        Test-StoreCommitted
        return
    }
    'draft_only' {
        if ($null -ne $app.PendingApplicationSubmission) {
            throw 'Pending submission found. Review it in Partner Center before retrying.'
        }
        Write-Host 'Verified DisplayRig access. No pending submission.'
        Invoke-StoreCli @('publish', $file.FullName, '--appId', $env:PRODUCT_ID, '--noCommit')
        Write-Host 'Microsoft Store CLI completed the draft upload without committing.'
        Test-StoreDraft
        return
    }
    'publish' {
        if ($null -ne $app.PendingApplicationSubmission) {
            throw 'Pending submission found. Review it in Partner Center or run with action=commit_draft.'
        }
        Write-Host 'Verified DisplayRig access. No pending submission.'
        Invoke-StoreCli @('publish', $file.FullName, '--appId', $env:PRODUCT_ID)
        Test-StoreCommitted
        return
    }
}
