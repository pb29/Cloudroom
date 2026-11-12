# 옛 Tauri 클라이언트와 GPUI 클라이언트를 밖에서 재서 견준다 (Windows).
# 두 실행 파일을 번갈아 켜고, 켤 때마다 창이 뜨기까지와 화면이 그려지기까지 걸린 시간, 가만히 둔 동안의 CPU, 메모리를 잰다.
#   powershell -ExecutionPolicy Bypass -File tools\bench.ps1 [-Gpui exe] [-Tauri exe] [-Runs 5] [-Settle 5] [-Idle 10] [-Json 파일] [-Shots 폴더]
# 실행 파일은 미리 만들어 둔다.
#   GPUI:  cargo build --profile dist -p cloudroom-app             -> target\dist\cloudroom-app.exe
#   Tauri: client 폴더에서 npm install; npm run tauri build -- --no-bundle  -> target\release\cloudroom.exe
# 한쪽만 있으면 그쪽만 잰다. 설치된 옛 클라이언트를 재려면 -Tauri로 그 실행 파일을 준다.
#
# 알아 둘 것:
# - e2e.ps1과 달리 실제 실행 파일을 켠다. 둘 다 %LOCALAPPDATA%\Cloudroom\settings.json을 읽고 거기 적힌 서버에 붙는다.
#   같은 설정에서 견주려는 것이므로 그대로 둔다. 옛 클라이언트에는 앱 폴더를 바꾸는 길(CLOUDROOM_HOME)이 없다.
# - 두 클라이언트는 중복 실행을 서로 막는다. 켜져 있는 Cloudroom을 끄고 돌린다.
# - 재는 동안 창을 가리거나 옮기지 않아도 되지만, 다른 일을 하면 숫자가 흔들린다. 첫 실행은 디스크 캐시가 비어 있어 느릴 수 있어서 가운데값을 본다.
# - 끌 때는 창을 닫아 보고, 트레이로 숨는 설정이면 남은 프로세스를 강제로 끝낸다.
#
# 재는 값 (프로세스 값은 자식까지 더한다. Tauri는 WebView2 프로세스들이 자식으로 붙는다):
#   window_ms   실행부터 창이 보이기까지
#   content_ms  실행부터 창 안이 한 가지 색이 아니게 되기까지 (첫 화면이 그려진 때). PrintWindow로 찍어 격자로 색을 센다.
#   mem_mb      유휴 구간 끝의 전용 작업 집합 (작업 관리자의 "메모리")
#   commit_mb   유휴 구간 끝의 커밋 크기 (Private Bytes)
#   cpu_pct     유휴 구간의 CPU 시간 / 구간 길이. 코어 하나가 100이다.
#   procs, threads  프로세스 수와 스레드 수
param(
    [string]$Gpui = (Join-Path $PSScriptRoot "..\target\dist\cloudroom-app.exe"),
    [string]$Tauri = (Join-Path $PSScriptRoot "..\target\release\cloudroom.exe"),
    [int]$Runs = 5,
    # 화면이 그려진 뒤 유휴 구간을 재기 전에 기다리는 초.
    [int]$Settle = 5,
    # 유휴 구간의 초.
    [int]$Idle = 10,
    # 결과를 JSON으로 남길 파일.
    [string]$Json = "",
    # 화면이 그려졌다고 본 순간의 PNG를 남길 폴더. content_ms가 이상할 때 무엇을 보고 판단했는지 확인한다.
    [string]$Shots = "",
    # 창이나 화면을 기다리는 한도(초).
    [int]$Timeout = 30
)
$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [Text.Encoding]::UTF8

Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;

public static class CloudroomBench {
    [StructLayout(LayoutKind.Sequential)] struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] struct POINT { public int X, Y; }
    delegate bool EnumProc(IntPtr window, IntPtr param);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc callback, IntPtr param);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out RECT rect);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr window, out RECT rect);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr window, ref POINT point);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();

    // 창 안을 GRID x GRID 격자로 찍어 색이 MIN_COLORS가지 이상이면 그려진 것으로 본다. 빈 창은 한 가지 색이다.
    const int GRID = 24;
    const int MIN_COLORS = 8;

    public class Launch {
        public Process Process;
        // 못 쟀으면 -1.
        public double WindowMs = -1;
        public double ContentMs = -1;
        public bool ExitedEarly;
    }

    // 프로세스의 보이는 최상위 창 가운데 가장 큰 것. 트레이나 메시지용 작은 창은 뺀다.
    static IntPtr MainWindow(uint pid) {
        IntPtr found = IntPtr.Zero;
        long best = 0;
        EnumWindows(delegate(IntPtr window, IntPtr param) {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            RECT rect;
            if (owner != pid || !IsWindowVisible(window) || !GetWindowRect(window, out rect)) return true;
            long width = rect.Right - rect.Left, height = rect.Bottom - rect.Top;
            if (width >= 200 && height >= 200 && width * height > best) { best = width * height; found = window; }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    // PW_RENDERFULLCONTENT(2)는 GPU로 그린 창도 찍고, 다른 창에 가려져 있어도 된다.
    static bool HasContent(IntPtr window, string shot) {
        RECT outer, client;
        if (!GetWindowRect(window, out outer) || !GetClientRect(window, out client)) return false;
        POINT origin = new POINT();
        ClientToScreen(window, ref origin);
        int width = outer.Right - outer.Left, height = outer.Bottom - outer.Top;
        int left = origin.X - outer.Left, top = origin.Y - outer.Top;
        if (width <= 0 || height <= 0 || client.Right < 64 || client.Bottom < 64) return false;
        using (Bitmap bitmap = new Bitmap(width, height, PixelFormat.Format32bppRgb)) {
            using (Graphics graphics = Graphics.FromImage(bitmap)) {
                IntPtr dc = graphics.GetHdc();
                try { PrintWindow(window, dc, 2); } finally { graphics.ReleaseHdc(dc); }
            }
            HashSet<int> colors = new HashSet<int>();
            BitmapData data = bitmap.LockBits(new Rectangle(0, 0, width, height), ImageLockMode.ReadOnly, PixelFormat.Format32bppRgb);
            try {
                for (int row = 1; row < GRID; row++) {
                    for (int column = 1; column < GRID; column++) {
                        int x = left + client.Right * column / GRID, y = top + client.Bottom * row / GRID;
                        if (x < 0 || y < 0 || x >= width || y >= height) continue;
                        colors.Add(Marshal.ReadInt32(data.Scan0, y * data.Stride + x * 4) & 0xFFFFFF);
                    }
                }
            } finally { bitmap.UnlockBits(data); }
            if (colors.Count < MIN_COLORS) return false;
            if (!String.IsNullOrEmpty(shot)) bitmap.Save(shot, ImageFormat.Png);
            return true;
        }
    }

    public static Launch Start(string exe, int timeoutMs, string shot) {
        SetProcessDPIAware();
        ProcessStartInfo info = new ProcessStartInfo(exe);
        info.UseShellExecute = false;
        info.WorkingDirectory = Path.GetDirectoryName(exe);
        Launch launch = new Launch();
        Stopwatch watch = Stopwatch.StartNew();
        launch.Process = Process.Start(info);
        IntPtr window = IntPtr.Zero;
        while (watch.ElapsedMilliseconds < timeoutMs) {
            if (window == IntPtr.Zero) {
                window = MainWindow((uint)launch.Process.Id);
                if (window == IntPtr.Zero) {
                    if (launch.Process.HasExited) { launch.ExitedEarly = true; break; }
                    Thread.Sleep(2);
                    continue;
                }
                launch.WindowMs = watch.Elapsed.TotalMilliseconds;
            }
            if (HasContent(window, shot)) { launch.ContentMs = watch.Elapsed.TotalMilliseconds; break; }
            if (launch.Process.HasExited) { launch.ExitedEarly = true; break; }
            Thread.Sleep(5);
        }
        return launch;
    }
}
'@

$apps = @()
foreach ($candidate in @(@{ Name = "gpui"; Path = $Gpui }, @{ Name = "tauri"; Path = $Tauri })) {
    if (Test-Path $candidate.Path -PathType Leaf) {
        $candidate.Path = (Resolve-Path $candidate.Path).Path
        $apps += $candidate
    } else {
        Write-Output "$($candidate.Name): 실행 파일이 없어 건너뛴다 ($($candidate.Path))"
    }
}
if (-not $apps) { throw "잴 실행 파일이 없다. 파일 머리의 빌드 방법을 본다." }

# 켜져 있는 Cloudroom이 있으면 새로 켠 쪽이 그 창만 부르고 바로 끝난다.
$names = @("cloudroom", "cloudroom-app") + ($apps | ForEach-Object { [IO.Path]::GetFileNameWithoutExtension($_.Path) }) | Select-Object -Unique
$running = @(Get-Process -Name $names -ErrorAction SilentlyContinue)
if ($running) { throw "Cloudroom이 켜져 있다 (PID $($running.Id -join ', ')). 끄고 다시 돌린다." }
if ($env:CLOUDROOM_HOME) { Write-Output "주의: CLOUDROOM_HOME이 잡혀 있다. GPUI 쪽만 그 폴더를 쓰므로 두 쪽의 설정이 다를 수 있다." }
if ($Shots) { New-Item -ItemType Directory -Force $Shots | Out-Null; $Shots = (Resolve-Path $Shots).Path }

# 뿌리 프로세스와 그 뒤에 생긴 자손의 PID. PID가 다시 쓰였을 수 있으므로 뿌리보다 먼저 생긴 것은 뺀다.
function Get-Tree([System.Diagnostics.Process]$root) {
    $children = @{}
    foreach ($process in Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, CreationDate) {
        if ($process.CreationDate -and $process.CreationDate -ge $root.StartTime.AddSeconds(-1)) {
            $children[[int]$process.ParentProcessId] = @($children[[int]$process.ParentProcessId]) + [int]$process.ProcessId
        }
    }
    $tree = @()
    $queue = New-Object System.Collections.Queue
    if (-not $root.HasExited) { $queue.Enqueue($root.Id) }
    while ($queue.Count) {
        $id = $queue.Dequeue()
        if ($tree -contains $id) { continue }
        $tree += $id
        foreach ($child in $children[$id]) { if ($child) { $queue.Enqueue($child) } }
    }
    $tree
}

# PID마다 지금까지 쓴 CPU 시간(초).
function Get-CpuSeconds([int[]]$ids) {
    $seconds = @{}
    foreach ($process in Get-Process -Id $ids -ErrorAction SilentlyContinue) {
        try { $seconds[$process.Id] = $process.TotalProcessorTime.TotalSeconds } catch {}
    }
    $seconds
}

function Stop-Tree([System.Diagnostics.Process]$root, [int[]]$ids) {
    if (-not $root.HasExited) {
        try { [void]$root.CloseMainWindow() } catch {}
        [void]$root.WaitForExit(3000)
    }
    if (-not $root.HasExited) { cmd /c "taskkill /PID $($root.Id) /T /F > NUL 2>&1" }
    # 뿌리가 먼저 끝나 고아가 된 자식(WebView2)과 중복 실행 표식이 사라질 때까지 기다린다.
    for ($tries = 0; $tries -lt 50; $tries++) {
        $left = @(Get-Process -Id $ids -ErrorAction SilentlyContinue | Where-Object { -not $_.HasExited })
        if (-not $left) { return }
        if ($tries -eq 20) { $left | Stop-Process -Force -ErrorAction SilentlyContinue }
        Start-Sleep -Milliseconds 100
    }
}

function Measure-Run($app, [int]$run) {
    $shot = if ($Shots) { Join-Path $Shots "$($app.Name)-$run.png" } else { "" }
    $launch = [CloudroomBench]::Start($app.Path, $Timeout * 1000, $shot)
    $root = $launch.Process
    $ids = @($root.Id)
    try {
        if ($launch.ExitedEarly) { throw "$($app.Name): 창이 그려지기 전에 끝났다 (종료 코드 $($root.ExitCode)). 다른 Cloudroom이 켜져 있지 않은지 본다." }
        if ($launch.WindowMs -lt 0) { throw "$($app.Name): ${Timeout}초 안에 창이 뜨지 않았다." }
        Start-Sleep -Seconds $Settle
        $ids = @(Get-Tree $root)
        $before = Get-CpuSeconds $ids
        $watch = [Diagnostics.Stopwatch]::StartNew()
        Start-Sleep -Seconds $Idle
        $after = Get-CpuSeconds $ids
        $elapsed = $watch.Elapsed.TotalSeconds
        if ($root.HasExited) { throw "$($app.Name): 재는 도중에 끝났다 (종료 코드 $($root.ExitCode))." }
        $cpu = 0.0
        foreach ($id in $after.Keys) { if ($before.ContainsKey($id)) { $cpu += $after[$id] - $before[$id] } }
        $ids = @(Get-Tree $root)
        $filter = ($ids | ForEach-Object { "IDProcess=$_" }) -join " OR "
        $counters = @(Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter $filter)
        [pscustomobject]@{
            app        = $app.Name
            run        = $run
            window_ms  = [math]::Round($launch.WindowMs)
            content_ms = if ($launch.ContentMs -ge 0) { [math]::Round($launch.ContentMs) } else { $null }
            mem_mb     = [math]::Round(($counters | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB, 1)
            commit_mb  = [math]::Round(($counters | Measure-Object PrivateBytes -Sum).Sum / 1MB, 1)
            cpu_pct    = [math]::Round($cpu / $elapsed * 100, 2)
            procs      = $counters.Count
            threads    = [int]($counters | Measure-Object ThreadCount -Sum).Sum
        }
    } finally {
        Stop-Tree $root $ids
    }
}

function Median($values) {
    $sorted = @($values | Where-Object { $null -ne $_ } | Sort-Object)
    if (-not $sorted.Count) { return $null }
    $middle = [int][math]::Floor($sorted.Count / 2)
    if ($sorted.Count % 2) { $sorted[$middle] } else { [math]::Round(($sorted[$middle - 1] + $sorted[$middle]) / 2, 2) }
}

$metrics = "window_ms", "content_ms", "mem_mb", "commit_mb", "cpu_pct", "procs", "threads"
$layout = "{0,-8}{1,5}{2,11}{3,12}{4,9}{5,11}{6,9}{7,7}{8,9}"
function Show($row, $label) {
    $cells = @($row.app, $label) + ($metrics | ForEach-Object { if ($null -eq $row.$_) { "-" } else { $row.$_ } })
    Write-Output ($layout -f $cells)
}

foreach ($app in $apps) { Write-Output ("{0,-6} {1}  ({2:N1} MB)" -f $app.Name, $app.Path, ((Get-Item $app.Path).Length / 1MB)) }
Write-Output "실행 ${Runs}번, 안정 ${Settle}초, 유휴 ${Idle}초. 대략 $([math]::Ceiling($Runs * $apps.Count * ($Settle + $Idle + 5) / 60))분 걸린다."
Write-Output ($layout -f (@("app", "run") + $metrics))
$rows = @()
# 번갈아 켜서 그 사이 기계 상태가 달라져도 한쪽에만 쏠리지 않게 한다.
for ($run = 1; $run -le $Runs; $run++) {
    foreach ($app in $apps) {
        $row = Measure-Run $app $run
        $rows += $row
        Show $row $run
    }
}

Write-Output ""
Write-Output "가운데값"
$summary = @()
foreach ($app in $apps) {
    $median = [ordered]@{ app = $app.Name; exe_mb = [math]::Round((Get-Item $app.Path).Length / 1MB, 1) }
    foreach ($metric in $metrics) { $median[$metric] = Median ($rows | Where-Object { $_.app -eq $app.Name } | ForEach-Object { $_.$metric }) }
    $summary += [pscustomobject]$median
    Show $summary[-1] "med"
}
if ($summary.Count -eq 2) {
    # 첫째(gpui)가 둘째(tauri)의 몇 배인지. 1보다 작으면 GPUI 쪽이 작다.
    $ratio = [ordered]@{ app = "$($summary[0].app)/$($summary[1].app)" }
    foreach ($metric in $metrics) {
        $ratio[$metric] = if ($summary[0].$metric -and $summary[1].$metric) { "x{0:N2}" -f ($summary[0].$metric / $summary[1].$metric) } else { $null }
    }
    Write-Output ($layout -f (@("", "") + ($metrics | ForEach-Object { if ($null -eq $ratio[$_]) { "-" } else { $ratio[$_] } })))
    Write-Output "(마지막 줄은 $($ratio.app). 1보다 작으면 $($summary[0].app) 쪽이 작다.)"
}
if ($Json) {
    $report = [ordered]@{ at = (Get-Date).ToString("s"); runs = $Runs; settle = $Settle; idle = $Idle; summary = $summary; rows = $rows }
    [IO.File]::WriteAllText($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Json), ($report | ConvertTo-Json -Depth 4))
    Write-Output "기록: $Json"
}
