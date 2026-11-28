[CmdletBinding()]
param(
    [ValidateSet('Start','Stop','Status','StudyKey','OpenAccount','AccountKey','CloseAccount','AccountStatus','RecordAccountApproval')]
    [string] $Action = 'Start',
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
$project = 'godspeed-native'
$compose = @('compose','--project-name',$project,'--file',(Join-Path $PSScriptRoot 'compose.yaml'),'--profile','account','--profile','tutor')
$provider = [bool]($AuthIPv4 -or $ApiIPv4)
function Invoke-Compose {
    & $docker --context desktop-linux @compose @args
    if ($LASTEXITCODE -ne 0) { throw "Godspeed step failed ($($args[0])). Check that Docker Desktop is running." }
}
function Read-Key([string] $Service, [string] $Path) {
    $key = Invoke-Compose exec -T $Service cat $Path
    if ($key -cnotmatch '^[a-f0-9]{64}$') { throw 'The private access key is unavailable.' }
    return $key
}

switch ($Action) {
    'Status' { Invoke-Compose ps --all; return }
    'Stop' { Invoke-Compose down --remove-orphans; return }
    'StudyKey' { Read-Key view /tmp/study-access-key; return }
    'AccountKey' { Read-Key account /tmp/account-access-key; return }
    'OpenAccount' {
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

$services = @('view','broker')
if ($Model) { $services += @('teacher','helper') }
if ($AccountSetup) { $services += @('account') }
$names = @('GODSPEED_TEACHER_MODEL','LH_AUTH_IPV4','LH_API_IPV4','COMPOSE_DISABLE_ENV_FILE')
$previous = @{}
foreach ($name in $names) { $previous[$name] = [Environment]::GetEnvironmentVariable($name, 'Process') }

try {
    $env:COMPOSE_DISABLE_ENV_FILE = '1'
    $env:GODSPEED_TEACHER_MODEL = $Model
    if ($provider) {
        foreach ($pin in @($AuthIPv4, $ApiIPv4)) {
            $ip = $null
            if (-not $pin -or -not [Net.IPAddress]::TryParse($pin, [ref] $ip) -or
                $ip.AddressFamily -ne 'InterNetwork' -or $ip.ToString() -cne $pin -or [Net.IPAddress]::IsLoopback($ip)) {
                throw 'Both verified provider IPv4 addresses are required.'
            }
        }
        $env:LH_AUTH_IPV4 = $AuthIPv4
        $env:LH_API_IPV4 = $ApiIPv4
        $compose += @('--file', (Join-Path $PSScriptRoot 'compose.provider.yaml'))
        $services += @('egress')
    } else {
        $running = & $docker --context desktop-linux container ls --quiet --filter "label=com.docker.compose.project=$project" --filter 'label=com.docker.compose.service=egress'
        if ($LASTEXITCODE -ne 0) { throw 'Could not check the provider relay status.' }
        if ($running) { throw 'Stop Godspeed before opening it with provider access disabled.' }
    }
    Invoke-Compose run --rm --no-deps prepare
    Invoke-Compose up --detach --wait --wait-timeout 55 --no-build @services
    Write-Output 'Open Godspeed at http://godspeed.localhost:3228/unlock. Unlock as user godspeed with the private key from -Action StudyKey.'
    if ($AccountSetup) { Write-Output 'Use -Action OpenAccount to open the separate account window and -Action AccountKey for its private access key.' }
} finally {
    foreach ($name in $names) { [Environment]::SetEnvironmentVariable($name, $previous[$name], 'Process') }
}
