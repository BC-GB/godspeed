[CmdletBinding()]
param(
    [ValidateSet('Build','Start','Stop','Status','StudyKey','OpenAccount','AccountKey','CloseAccount','AccountStatus','RecordAccountApproval')]
    [string] $Action = 'Start',
    [ValidateSet('Key','Local')]
    [string] $StudyAccess,
    [ValidatePattern('^[A-Za-z0-9._-]{1,120}$')]
    [string] $Model,
    [switch] $AccountSetup,
    [string] $AccountApprovalFile,
    [string] $AuthIPv4,
    [string] $ApiIPv4
)

$ErrorActionPreference = 'Stop'
$docker = Join-Path $env:ProgramFiles 'Docker\Docker\resources\bin\docker.exe'
if (-not (Test-Path -LiteralPath $docker -PathType Leaf)) { throw 'Docker Desktop is required.' }
. (Join-Path $PSScriptRoot 'Images.ps1')
if ($Action -eq 'Build') {
    Build-IsolatedImages
    return
}

$project = 'godspeed-native'
$compose = @('compose','--project-name',$project,'--file',(Join-Path $PSScriptRoot 'compose.yaml'),'--profile','account','--profile','tutor')
$provider = [bool]($AuthIPv4 -or $ApiIPv4)
function Invoke-Compose {
    & $docker --context desktop-linux @compose @args
    if ($LASTEXITCODE -ne 0) { throw "Godspeed step failed ($($args[0])). Check that Docker Desktop is running." }
}
function Test-PublicIPv4([string] $Value) {
    $ip = $null
    if (-not $Value -or -not [Net.IPAddress]::TryParse($Value, [ref] $ip) -or
        $ip.AddressFamily -ne 'InterNetwork' -or $ip.ToString() -cne $Value) { return $false }
    $bytes = $ip.GetAddressBytes()
    [uint64] $number = ([uint64]$bytes[0] -shl 24) -bor ([uint64]$bytes[1] -shl 16) -bor
        ([uint64]$bytes[2] -shl 8) -bor [uint64]$bytes[3]
    # IANA special-purpose and non-unicast ranges are never provider endpoints.
    $blocked = @(
        @('0.0.0.0',8), @('10.0.0.0',8), @('100.64.0.0',10), @('127.0.0.0',8),
        @('169.254.0.0',16), @('172.16.0.0',12), @('192.0.0.0',24), @('192.0.2.0',24),
        @('192.31.196.0',24), @('192.52.193.0',24), @('192.88.99.0',24), @('192.168.0.0',16),
        @('192.175.48.0',24), @('198.18.0.0',15), @('198.51.100.0',24), @('203.0.113.0',24),
        @('224.0.0.0',4), @('240.0.0.0',4)
    )
    foreach ($range in $blocked) {
        $base = [Net.IPAddress]::Parse($range[0]).GetAddressBytes()
        [uint64] $first = ([uint64]$base[0] -shl 24) -bor ([uint64]$base[1] -shl 16) -bor
            ([uint64]$base[2] -shl 8) -bor [uint64]$base[3]
        [int] $prefix = $range[1]
        [uint64] $mask = if ($prefix -eq 0) { 0 } else { (0xffffffffL -shl (32 - $prefix)) -band 0xffffffffL }
        if (($number -band $mask) -eq ($first -band $mask)) { return $false }
    }
    return $true
}
function Read-Key([string] $Service, [string] $Path) {
    $key = Invoke-Compose exec -T $Service cat $Path
    if ($key -cnotmatch '^[a-f0-9]{64}$') { throw 'The private access key is unavailable.' }
    return $key
}
function Get-StudyAccessMode {
    if ($StudyAccess) { return $StudyAccess }
    $mode = & git -C $PSScriptRoot config --local --get godspeed.studyAccess
    if ($LASTEXITCODE -eq 1) { return 'Key' }
    if ($LASTEXITCODE -ne 0 -or $mode -notin @('Key','Local')) { throw 'Choose Key or Local for Study access.' }
    return $mode
}

$names = @('GODSPEED_LOCAL_ACCESS','GODSPEED_TEACHER_MODEL','GODSPEED_PROVIDER_PLAN','LH_AUTH_IPV4','LH_API_IPV4','COMPOSE_DISABLE_ENV_FILE','COMPOSE_ENV_FILES') + @($imageVariables.Values)
$previous = @{}
foreach ($name in $names) { $previous[$name] = [Environment]::GetEnvironmentVariable($name, 'Process') }

try {
    foreach ($name in $names) { [Environment]::SetEnvironmentVariable($name, $null, 'Process') }
    $env:COMPOSE_DISABLE_ENV_FILE = '1'
    if ($Action -in @('Start','AccountStatus','RecordAccountApproval')) { Use-IsolatedImages }
    switch ($Action) {
        'Status' { Invoke-Compose ps --all; return }
        'Stop' { Invoke-Compose down --remove-orphans; return }
        'StudyKey' { Read-Key view /tmp/study-access-key; return }
        'AccountKey' { Read-Key account /tmp/account-access-key; return }
        'OpenAccount' {
            if ((Get-StudyAccessMode) -eq 'Local') {
                Start-Process 'http://godspeed.localhost:3228/settings?section=teacher'
                return
            }
            Start-Process 'http://127.0.0.1:3229/account.html'
            Write-Output 'Unlock with user godspeed and the private access key from -Action AccountKey.'
            return
        }
        'CloseAccount' { Invoke-Compose stop account account-net; return }
        'AccountStatus' { Invoke-Compose run --rm --no-deps -T admission status; return }
        'RecordAccountApproval' {
            if (-not $AccountApprovalFile) { throw 'Provide the approved account record using -AccountApprovalFile.' }
            $file = Get-Item -LiteralPath $AccountApprovalFile
            if ($file.PSIsContainer -or $file.Length -gt 4096) { throw 'Expected a private account approval file.' }
            Get-Content -LiteralPath $file.FullName -Raw |
                & $docker --context desktop-linux @compose run --rm --no-deps -T admission approve
            if ($LASTEXITCODE -ne 0) { throw 'Godspeed account approval failed.' }
            return
        }
    }

    $accessMode = Get-StudyAccessMode
    if ($accessMode -eq 'Local') {
        $engineVersion = & $docker --context desktop-linux version --format '{{.Server.Version}}'
        if ($LASTEXITCODE -ne 0 -or $engineVersion -notmatch '^(\d+)\.' -or [int] $Matches[1] -lt 28) {
            throw 'Local Study access requires Docker Engine 28 or later for loopback-only publishing.'
        }
        $env:GODSPEED_LOCAL_ACCESS = '1'
    }

    $services = @('view','broker')
    $disabled = @()
    if ($Model) { $services += @('tutor') } else { $disabled += @('tutor') }
    if ($AccountSetup) { $services += @('account') } else { $disabled += @('account','account-net') }
    $env:GODSPEED_TEACHER_MODEL = $Model
    if ($provider) {
        foreach ($pin in @($AuthIPv4, $ApiIPv4)) {
            if (-not (Test-PublicIPv4 $pin)) {
                throw 'Both verified provider IPv4 addresses must be globally routable.'
            }
        }
        $env:LH_AUTH_IPV4 = $AuthIPv4
        $env:LH_API_IPV4 = $ApiIPv4
        if ($accessMode -eq 'Local') { $env:GODSPEED_PROVIDER_PLAN = '1' }
        $compose += @('--file', (Join-Path $PSScriptRoot 'compose.provider.yaml'))
        $services += @('egress')
    } else {
        $running = & $docker --context desktop-linux container ls --quiet --filter "label=com.docker.compose.project=$project" --filter 'label=com.docker.compose.service=egress'
        if ($LASTEXITCODE -ne 0) { throw 'Could not check the provider relay status.' }
        if ($running) { throw 'Stop Godspeed before opening it with provider access disabled.' }
    }
    if ($disabled.Count) { Invoke-Compose stop @disabled }
    Invoke-Compose run --rm --no-deps --remove-orphans prepare
    Invoke-Compose up --detach --wait --wait-timeout 55 --no-build --remove-orphans @services
    if ($StudyAccess) { Invoke-SourceGit config --local godspeed.studyAccess $accessMode }
    if ($accessMode -eq 'Local') { Write-Output 'Open Godspeed at http://godspeed.localhost:3228 on this computer.' }
    else { Write-Output 'Open Godspeed at http://godspeed.localhost:3228/unlock. Unlock as user godspeed with the private key from -Action StudyKey.' }
    if ($AccountSetup) {
        if ($accessMode -eq 'Local') { Write-Output 'Connect ChatGPT in Settings, under Teacher.' }
        else { Write-Output 'Use -Action OpenAccount to open the separate account window and -Action AccountKey for its private access key.' }
    }
} finally {
    foreach ($name in $names) { [Environment]::SetEnvironmentVariable($name, $previous[$name], 'Process') }
}
