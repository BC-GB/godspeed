$imageVariables = [ordered] @{
    study = 'GODSPEED_STUDY_IMAGE'
    view = 'GODSPEED_VIEW_IMAGE'
    broker = 'GODSPEED_BROKER_IMAGE'
    firewall = 'GODSPEED_FIREWALL_IMAGE'
    tutor = 'GODSPEED_TUTOR_IMAGE'
    egress = 'GODSPEED_EGRESS_IMAGE'
}

function Invoke-SourceGit {
    $result = & git -C $PSScriptRoot @args
    if ($LASTEXITCODE -ne 0) { throw 'Run this launcher from a Git clone of Godspeed.' }
    $result
}

function Get-SourceRevision {
    if (Invoke-SourceGit status --porcelain --untracked-files=no) {
        throw 'Commit or restore tracked changes before building or starting Godspeed.'
    }
    $revision = Invoke-SourceGit rev-parse --verify HEAD
    if ($revision -cnotmatch '^[a-f0-9]{40}$') { throw 'The Godspeed checkout needs a committed revision.' }
    $revision
}

function Get-ImageReceipt([string] $Revision) {
    Join-Path (Invoke-SourceGit rev-parse --absolute-git-dir) "godspeed-images-$Revision.json"
}

function Get-IsolatedImage([string] $Reference, [string] $Revision, [string] $Role) {
    $format = '{{.Id}} {{.Os}}/{{.Architecture}} {{json .Config.Labels}}'
    $line = & $docker --context desktop-linux image inspect --format $format $Reference
    if ($LASTEXITCODE -ne 0) { throw "The $Role image is missing. Run Godspeed.ps1 -Action Build." }
    $identity = $line -split ' ', 3
    $labels = ConvertFrom-Json $identity[2]
    if ($identity[0] -cnotmatch '^sha256:[a-f0-9]{64}$' -or $identity[1] -cne 'linux/amd64' -or
        $labels.'org.opencontainers.image.revision' -cne $Revision -or
        $labels.'org.godspeed.isolated.role' -cne $Role) {
        throw "The $Role image does not match this checkout. Run Godspeed.ps1 -Action Build."
    }
    $identity[0]
}

function Build-IsolatedImages {
    $revision = Get-SourceRevision
    $receipt = Get-ImageReceipt $revision
    $buildId = [Guid]::NewGuid().ToString('N')
    $scratch = Join-Path ([IO.Path]::GetTempPath()) "godspeed-build-$buildId"
    $source = Join-Path $scratch 'source'
    $archive = Join-Path $scratch 'source.tar'
    $draft = "$receipt.$buildId.tmp"
    $images = [ordered] @{}
    $tags = @()
    $saved = $false
    try {
        $null = New-Item -ItemType Directory -Path $source -Force
        $root = Invoke-SourceGit rev-parse --show-toplevel
        & git -C $root archive --format=tar -o $archive $revision
        if ($LASTEXITCODE -ne 0) { throw 'Could not archive the committed Godspeed source.' }
        & tar -xf $archive -C $source
        if ($LASTEXITCODE -ne 0) { throw 'Could not unpack the committed Godspeed source.' }

        $dockerfile = Join-Path $source 'deploy/isolated/Dockerfile'
        foreach ($role in $imageVariables.Keys) {
            $tag = "godspeed-source:$buildId-$role"
            $tags += $tag
            & $docker --context desktop-linux build --load --platform linux/amd64 --file $dockerfile --target $role --tag $tag `
                --label "org.opencontainers.image.revision=$revision" --label "org.godspeed.isolated.role=$role" $source
            if ($LASTEXITCODE -ne 0) { throw "Could not build the Godspeed $role image." }
            $images[$role] = Get-IsolatedImage $tag $revision $role
        }

        $json = @{ revision = $revision; images = $images } | ConvertTo-Json
        [IO.File]::WriteAllText($draft, $json)
        if ([IO.File]::Exists($receipt)) {
            [IO.File]::Replace($draft, $receipt, [NullString]::Value)
        } else {
            [IO.File]::Move($draft, $receipt)
        }
        $saved = $true
        Write-Output "Built six isolated Godspeed images for $revision. Run Godspeed.ps1 to start."
    } finally {
        if (-not $saved) {
            foreach ($tag in $tags) {
                & $docker --context desktop-linux image rm $tag 2>$null | Out-Null
            }
        }
        if (Test-Path -LiteralPath $draft) { Remove-Item -LiteralPath $draft -Force }
        if (Test-Path -LiteralPath $scratch) { Remove-Item -LiteralPath $scratch -Recurse -Force }
    }
}

function Use-IsolatedImages {
    $revision = Get-SourceRevision
    $path = Get-ImageReceipt $revision
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw 'Run Godspeed.ps1 -Action Build for this checkout before starting Godspeed.'
    }
    $receipt = Get-Content -LiteralPath $path -Raw | ConvertFrom-Json
    if ($receipt.revision -cne $revision) { throw 'The image receipt does not match this checkout. Rebuild Godspeed.' }
    foreach ($role in $imageVariables.Keys) {
        $id = $receipt.images.$role
        if ($id -cnotmatch '^sha256:[a-f0-9]{64}$' -or (Get-IsolatedImage $id $revision $role) -cne $id) {
            throw "The $role image receipt is invalid. Run Godspeed.ps1 -Action Build."
        }
        [Environment]::SetEnvironmentVariable($imageVariables[$role], $id, 'Process')
    }
}
