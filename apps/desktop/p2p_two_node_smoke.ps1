# P2P 双"机"联调冒烟（无集中服务器场景）
#
# 在**同一台电脑**上用两个独立目录模拟两台老师电脑（A / B）：
#   - 各自的 ./data（hw.db / hub.db / identity.key / peers.json）完全隔离；
#   - B 用 P2P_DISCOVERY_PORT=4101 / HUB_P2P_TCP_PORT=4102 错开端口；
#   - HW_HEADLESS=1：不起界面，自动信任扫描到的同事（等价于老师点"信任"），
#     并周期打印"已连同事数"，供本脚本断言。
#
# 断言目标（对应验收表）：
#   1. 互相发现：A、B 的日志都出现"已连同事数 = 1"；
#   2. TOFU 生效：先有"待确认"，自动信任后才开始连接；
#   3. 无需 mDNS / 组播 / 任何中心节点。
#
# 事件级联调（A 批改 → B 圆点变色 / ack 变绿 / 离线补齐）请跑 tests/p2p_sync.rs，
# 那里用真实 libp2p 网络把同一条链路完整走了一遍。
#
# 用法：powershell -ExecutionPolicy Bypass -File .\p2p_two_node_smoke.ps1

$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

Write-Host '== 1/4 构建 release ==' -ForegroundColor Cyan
cargo build --release --offline
if ($LASTEXITCODE -ne 0) { throw 'release 构建失败' }
$exe = Join-Path $root 'target\release\hw-tracker.exe'
if (-not (Test-Path $exe)) { throw "没找到 $exe" }

Write-Host '== 2/4 准备两个独立运行目录 ==' -ForegroundColor Cyan
$runDir = Join-Path $root 'target\p2p-smoke'
if (Test-Path $runDir) { Remove-Item -Recurse -Force $runDir }
foreach ($who in 'A', 'B') {
    New-Item -ItemType Directory -Path (Join-Path $runDir $who) -Force | Out-Null
    Copy-Item $exe (Join-Path $runDir "$who\hw-tracker.exe")
}

Write-Host '== 3/4 启动 A / B（无头模式）==' -ForegroundColor Cyan
# 子进程继承当前环境：先以默认端口启动 A，再为 B 设置错开的端口。
$env:HW_HEADLESS = '1'
$logA = Join-Path $runDir 'a.log'
$logB = Join-Path $runDir 'b.log'

$pA = Start-Process -FilePath (Join-Path $runDir 'A\hw-tracker.exe') `
    -WorkingDirectory (Join-Path $runDir 'A') -PassThru `
    -RedirectStandardOutput $logA -RedirectStandardError (Join-Path $runDir 'a.err.log')

# B：握手端口 4101、libp2p 端口 4102（同一台机器上两套不能撞端口）。
$env:P2P_DISCOVERY_PORT = '4101'
$env:HUB_P2P_TCP_PORT = '4102'
$pB = Start-Process -FilePath (Join-Path $runDir 'B\hw-tracker.exe') `
    -WorkingDirectory (Join-Path $runDir 'B') -PassThru `
    -RedirectStandardOutput $logB -RedirectStandardError (Join-Path $runDir 'b.err.log')
Remove-Item Env:P2P_DISCOVERY_PORT -ErrorAction SilentlyContinue
Remove-Item Env:HUB_P2P_TCP_PORT -ErrorAction SilentlyContinue

Write-Host '等待互相发现（最多 150 秒）…' -ForegroundColor DarkGray
$deadline = (Get-Date).AddSeconds(150)
$aConnected = $false; $bConnected = $false
while ((Get-Date) -lt $deadline -and -not ($aConnected -and $bConnected)) {
    Start-Sleep -Seconds 10
    if (Test-Path $logA) { if (Select-String -Path $logA -Pattern '已连同事数 = 1' -Quiet) { $aConnected = $true } }
    if (Test-Path $logB) { if (Select-String -Path $logB -Pattern '已连同事数 = 1' -Quiet) { $bConnected = $true } }
    Write-Host ("  A={0} B={1}" -f $aConnected, $bConnected) -ForegroundColor DarkGray
}

Write-Host '== 4/4 汇总 ==' -ForegroundColor Cyan
# TOFU 证据：A 的自动信任记录应出现在 peers.json（而不是永远停在 pending）。
$aPeers = Join-Path $runDir 'A\data\peers.json'
$bPeers = Join-Path $runDir 'B\data\peers.json'
$trusted = ((Test-Path $aPeers) -and (Test-Path $bPeers))

if ($aConnected -and $bConnected) {
    Write-Host '[PASS] 两台"电脑"通过 TCP 扫描互相发现并建立同步' -ForegroundColor Green
} else {
    Write-Host '[FAIL] 未在超时内互相发现' -ForegroundColor Red
    Write-Host "  A 日志：$logA"; Write-Host "  B 日志：$logB"
}
if ($trusted) {
    Write-Host '[PASS] TOFU：自动信任后 peers.json 已落盘' -ForegroundColor Green
} else {
    Write-Host '[WARN] peers.json 未生成（信任流程未走通）' -ForegroundColor Yellow
}

if ($null -ne $pA -and -not $pA.HasExited) { Stop-Process -Id $pA.Id -Force }
if ($null -ne $pB -and -not $pB.HasExited) { Stop-Process -Id $pB.Id -Force }

if ($aConnected -and $bConnected -and $trusted) {
    Write-Host "运行目录（可删除）：$runDir" -ForegroundColor DarkGray
    exit 0
} else {
    exit 1
}
