# GPUI 클라이언트의 끝에서 끝까지 점검을 한 번에 돌린다 (Windows). macOS는 tools/e2e.sh를 쓴다.
# 점검마다 빈 앱 폴더(CLOUDROOM_HOME)와 로컬 서버를 만들어 쓰므로 실제 설정과 실제 서버는 건드리지 않는다. 창이 잠깐씩 뜬다.
#   powershell -ExecutionPolicy Bypass -File tools\e2e.ps1 [저장폴더]
# 저장폴더에 장면별 PNG가 남는다. 주지 않으면 임시 폴더를 쓴다.
# 확인이 하나라도 실패하면 종료 코드 1로 끝난다.
param([string]$Out = (Join-Path $env:TEMP ("cloudroom-e2e-" + [guid]::NewGuid().ToString("N").Substring(0, 8))))
$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Set-Location (Join-Path $PSScriptRoot "..")
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH" }
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$port = if ($env:CLOUDROOM_E2E_PORT) { $env:CLOUDROOM_E2E_PORT } else { "58231" }
# localhost 대신 숫자 주소를 쓴다. Windows는 localhost를 ::1부터 붙어 보는데, 로컬 서버는 IPv4만 들어서 연결마다 2초씩 늦는다.
$server = "http://127.0.0.1:$port"
$bin = "target\debug"

# cargo의 진행 표시는 stderr로 나오므로 cmd로 감싸 PowerShell이 오류로 여기지 않게 한다.
function Build([string]$cargoArgs) {
    cmd /c "cargo build -q $cargoArgs > NUL 2>&1"
    if ($LASTEXITCODE -eq 0) { return }
    # 실행 파일 여러 개를 한꺼번에 링크하다 메모리가 모자라면(LNK1102) 엉뚱한 오류로 끝난다. 둘씩만 돌려 다시 해 본다.
    cmd /c "cargo build -q -j 2 $cargoArgs 2>&1"
    if ($LASTEXITCODE -ne 0) { throw "빌드 실패: cargo build $cargoArgs" }
}
Build "-p cloudroom-server"
Build "-p cloudroom-app --example e2e_settings --example e2e_shell --example e2e_session --example e2e_account --example soak"
Build "-p cloudroom-core --example e2e_peer"

# 점검마다 새 앱 폴더를 쓴다. 설정 내용을 받아 적고 그 폴더를 CLOUDROOM_HOME으로 둔다.
function Use-Home([string]$name, [string]$settings) {
    $dir = Join-Path $Out "home-$name"
    if (Test-Path $dir) { Remove-Item -Recurse -Force $dir }
    New-Item -ItemType Directory -Force $dir | Out-Null
    [IO.File]::WriteAllText((Join-Path $dir "settings.json"), $settings)
    $env:CLOUDROOM_HOME = $dir
}
$guest = '{"serverUrl":"' + $server + '","isGuest":true,"nickname":"수줍은 수달"}'

# 실행 파일을 돌려 출력에서 결과 줄만 보여 준다. 종료 코드가 0이 아니거나 FAIL, panicked 줄이 있으면 실패로 센다.
$script:failed = $false
function Run([string]$command, [string]$pattern) {
    $lines = @(cmd /c "$command 2>&1")
    $code = $LASTEXITCODE
    $lines | Select-String -Pattern $pattern -CaseSensitive | ForEach-Object { $_.Line }
    if ($code -ne 0 -or ($lines | Select-String -Pattern "FAIL|panicked" -CaseSensitive -Quiet)) {
        $script:failed = $true
        Write-Output "실패: $command (종료 코드 $code)"
    }
}
# 뒤에서 돌 프로세스를 띄우고 출력을 파일에 남긴다.
function Start-Logged([string]$exe, [string[]]$arguments, [string]$log) {
    $options = @{ FilePath = $exe; PassThru = $true; WindowStyle = "Hidden"; RedirectStandardOutput = $log; RedirectStandardError = "$log.err" }
    if ($arguments) { $options.ArgumentList = $arguments }
    Start-Process @options
}

$serverProcess = $null
$peer = $null
try {
    Write-Output "== guest_rejoin (리듀서와 로컬 서버)"
    Run "cargo test -q -p cloudroom-core --test guest_rejoin" "test result|panicked"

    Write-Output "== e2e_settings (서버 없이)"
    Use-Home "settings" $guest
    Run "$bin\examples\e2e_settings.exe `"$Out\settings`"" "PASS|FAIL|SKIP|RESULT|panicked"

    Write-Output "== e2e_shell (플랫폼 셸: 닫기, 트레이, 중복 실행, 시스템 시작 항목)"
    Use-Home "shell" $guest
    Run "$bin\examples\e2e_shell.exe" "PASS|FAIL|SKIP|RESULT|panicked"

    New-Item -ItemType Directory -Force "$Out\session", "$Out\server-data" | Out-Null
    $env:PORT = $port
    $env:CLOUDROOM_DATA = "$Out\server-data"
    $serverProcess = Start-Logged "$bin\cloudroom-server.exe" @() "$Out\server.log"
    Remove-Item Env:PORT, Env:CLOUDROOM_DATA
    Start-Sleep -Seconds 1

    Write-Output "== e2e_account (로컬 서버: 가입, 로그아웃, 로그인, 별명, 게스트)"
    Use-Home "account" ('{"serverUrl":"' + $server + '"}')
    Run "$bin\examples\e2e_account.exe `"$Out\account`"" "PASS|FAIL|SKIP|RESULT|panicked"

    Write-Output "== 켤 때 구름으로 돌아오기 (구름 안에서 프로세스를 죽인 뒤 다시 켠다)"
    Use-Home "resume" $guest
    if (Test-Path "$Out\resume") { Remove-Item -Recurse -Force "$Out\resume" }
    $first = Start-Logged "$bin\examples\soak.exe" @("60", "--create", "`"$Out\resume`"") "$Out\resume-first.log"
    for ($tries = 0; $tries -lt 100 -and -not ((Test-Path "$Out\resume\code.txt") -and (Get-Item "$Out\resume\code.txt").Length -gt 0); $tries++) { Start-Sleep -Milliseconds 200 }
    Start-Sleep -Seconds 2
    Stop-Process -Id $first.Id -Force -ErrorAction SilentlyContinue
    $first.WaitForExit()
    $code = if (Test-Path "$Out\resume\code.txt") { "$(Get-Content "$Out\resume\code.txt" -Raw)".Trim() } else { "" }
    cmd /c "$bin\examples\soak.exe 6 > `"$Out\resume-second.log`" 2>&1"
    if ($code -and (Select-String -Path "$Out\resume-second.log" -Pattern "view=Session code=$code" -Quiet)) {
        Write-Output "PASS 다시 켜면 같은 구름($code)으로 돌아옴"
    } else {
        $script:failed = $true
        $seen = Select-String -Path "$Out\resume-second.log" -Pattern "soak: view" | ForEach-Object { $_.Line }
        Write-Output ("FAIL 다시 켜면 같은 구름으로 돌아옴: " + $(if ($seen) { $seen -join " / " } else { "기록 없음" }))
    }

    Write-Output "== e2e_session (로컬 서버와 상대역)"
    # 지난번의 코드가 남아 있으면 상대역이 없는 구름으로 들어가려 한다.
    Remove-Item "$Out\session\code.txt", "$Out\session\peer-leave.txt" -ErrorAction SilentlyContinue
    $peer = Start-Logged "$bin\examples\e2e_peer.exe" @($server, "`"$Out\session`"") "$Out\peer.log"
    Use-Home "session" $guest
    Run "$bin\examples\e2e_session.exe `"$Out\session`" $($serverProcess.Id)" "PASS|FAIL|SKIP|RESULT|panicked"
    if (-not $peer.WaitForExit(10000)) { Stop-Process -Id $peer.Id -Force -ErrorAction SilentlyContinue }
} finally {
    foreach ($process in @($peer, $serverProcess)) {
        if ($process -and -not $process.HasExited) { Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue }
    }
    Remove-Item Env:CLOUDROOM_HOME -ErrorAction SilentlyContinue
}
Write-Output "장면: $Out"
if ($script:failed) {
    Write-Output "실패한 확인이 있다."
    exit 1
}
