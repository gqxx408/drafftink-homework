# P2P 发布版冒烟：验证"双击 exe 就能用"这条线
#
# 做四件事：
#   1. cargo build --release（离线锁版本）
#   2. 把 exe 拷到一个干净的临时目录单独跑（不污染工程里的 data/）
#   3. 启动 8 秒后检查首启产物：data/identity.key（身份）、data/hub_secret（本地密钥）、
#      data/hw.db 与 data/hub.db（两本库分离）
#   4. 关掉进程并汇报每个检查项
#
# 为什么不用 `cargo run`：要验证的是"双击 exe"这条真实路径——
# 运行目录、相对路径 ./data、以及首启向导，全都跟 cargo run 不同。
#
# 用法：  powershell -ExecutionPolicy Bypass -File .\smoke_p2p_release.ps1

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

Write-Host '== 1/4 构建 release ==' -ForegroundColor Cyan
cargo build --release --offline
if ($LASTEXITCODE -ne 0) { throw 'release 构建失败' }

$exe = Join-Path $root 'target\release\hw-tracker.exe'
if (-not (Test-Path $exe)) { throw "没找到 $exe" }

Write-Host '== 2/4 准备干净的运行目录 ==' -ForegroundColor Cyan
$sandbox = Join-Path ([System.IO.Path]::GetTempPath()) ("hw-p2p-smoke-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $sandbox | Out-Null
$runExe = Join-Path $sandbox 'hw-tracker.exe'
Copy-Item $exe $runExe
Write-Host "运行目录：$sandbox"

Write-Host '== 3/4 首次启动（GUI 会弹出首启向导，8 秒后自动关）==' -ForegroundColor Cyan
$proc = Start-Process -FilePath $runExe -WorkingDirectory $sandbox -PassThru
Start-Sleep -Seconds 8

$data = Join-Path $sandbox 'data'
$checks = @{
    'identity.key（本机 P2P 身份）' = Join-Path $data 'identity.key'
    'hub_secret（hub-core 密钥）'   = Join-Path $data 'hub_secret'
    'hw.db（老师自己的账本）'        = Join-Path $data 'hw.db'
    'hub.db（P2P 第二本账）'         = Join-Path $data 'hub.db'
}

if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }

Write-Host '== 4/4 检查结果 ==' -ForegroundColor Cyan
$failed = 0
foreach ($k in $checks.Keys) {
    $p = $checks[$k]
    if (Test-Path $p) {
        $size = (Get-Item $p).Length
        Write-Host ("  [OK]   {0}  ({1} bytes)" -f $k, $size) -ForegroundColor Green
    } else {
        Write-Host ("  [FAIL] {0}  缺失：{1}" -f $k, $p) -ForegroundColor Red
        $failed++
    }
}

Write-Host ''
if ($failed -eq 0) {
    Write-Host '冒烟通过：首启产物齐全，两本库分离。' -ForegroundColor Green
    Write-Host '提示：双机发现请在同一局域网的两台电脑上各跑一次，' -ForegroundColor DarkGray
    Write-Host '      状态栏应显示「🔗 P2P 已连 N 位同事」；重启后身份不变（PeerId 稳定）。' -ForegroundColor DarkGray
    Write-Host "临时目录（可自行删除）：$sandbox" -ForegroundColor DarkGray
    exit 0
} else {
    Write-Host "冒烟失败：$failed 项缺失。" -ForegroundColor Red
    Write-Host "目录保留以便排查：$sandbox" -ForegroundColor Yellow
    exit 1
}
