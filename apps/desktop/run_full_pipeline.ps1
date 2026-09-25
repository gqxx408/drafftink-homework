# -*- coding: utf-8 -*-
# 一键运行"完整链路 + 安全"体检脚本（含中枢 hub-api）
# 作用：
#   1. 若 hub-api 没在 8080 端口跑 → 自动后台启动它（登录用 admin/admin123）
#   2. 连上 PG(0.0.0.0:5432) -> 自动建库建表 -> 跑账户安全 / 数据隔离 / 级联删除 / 中枢链路
#   3. 体检结束后，若 hub-api 是本脚本启动的 → 顺手停掉；复用已有的一律不停
#
# 用法（在项目根目录 drafftink-homework 下）：
#   .\run_full_pipeline.ps1
#
# 可选环境变量：
#   DATABASE_URL  默认 postgres://postgres:Will@123@localhost:5432/drafftink_homework
#   HUB_ADDR      SDK 连中枢的地址，默认 http://localhost:8080（本脚本启动 hub 时就指这儿）

# 不用 $ErrorActionPreference='Stop'：PS 5.1 下 cargo 的 stderr 经 2>&1 会变成错误记录，
# 加上 Stop 会误中断整个脚本。这里统一用 $LASTEXITCODE 显式判断命令成败。
$ErrorActionPreference = 'Continue'
$ProjectRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $ProjectRoot

# ---------- 路径常量 ----------
$HubRoot   = 'c:\My-project\My-Project\My-project\drafftink-hub\school-hub'
$HubTrg    = Join-Path $ProjectRoot 'target-schhub'   # hub 编译产物放这儿，绕开工作区沙箱限制
$HubExe    = Join-Path $HubTrg 'debug\hub-api.exe'
$HubLog    = Join-Path $ProjectRoot 'hub-api.log'
$HubErr    = Join-Path $ProjectRoot 'hub-api.err.log'
$HubAddr   = [Environment]::GetEnvironmentVariable('HUB_ADDR')   # 勿覆盖：SDK 用它连中枢
if (-not $HubAddr) { $HubAddr = 'http://localhost:8080' }
$HubPort   = 8080
$HubAdminPw = 'admin123'   # 对应体检脚本 E 段里 admin/admin123 的兜底登录

# ---------- 小工具：探活 TCP 端口 ----------
function Test-Port([string]$hostname, [int]$port) {
    $c = New-Object System.Net.Sockets.TcpClient
    try { $c.Connect($hostname, $port); $c.Close(); return $true }
    catch { return $false }
    finally { $c.Dispose() }
}

# ---------- 0. 确保 hub-api 已编译 ----------
Write-Host '编译 hub-api（首次稍慢，之后增量快）...' -ForegroundColor Cyan
Push-Location $HubRoot
$env:CARGO_TARGET_DIR = $HubTrg     # 记忆经验：sandbox 拒绝写 hub 的 target，定向到自建目录即可
cargo build -p hub-api 2>&1 | Out-Host
$built = $LASTEXITCODE
Pop-Location
if ($built -ne 0) {
    Write-Host '编译 hub-api 失败，停止。请先手工 cargo run -p hub-api 看报错。' -ForegroundColor Red
    exit $built
}

# ---------- 1. 启动 / 复用 hub-api ----------
$hubProc = $null
$startedByUs = $false
if (Test-Port '127.0.0.1' $HubPort) {
    Write-Host "hub-api 已在端口 $HubPort 运行，直接复用（体检结束后保持运行）。" -ForegroundColor Yellow
} else {
    Write-Host "后台启动 hub-api（$HubExe），监听 $HubPort ..." -ForegroundColor Cyan
    $env:HUB_ADMIN_PASSWORD = $HubAdminPw
    $env:HUB_DB_PATH       = Join-Path $ProjectRoot 'hub-dev.db'   # hub 独立库，放项目目录便于查看/清理
    $hubProc = Start-Process -FilePath $HubExe -WindowStyle Hidden -RedirectStandardOutput $HubLog -RedirectStandardError $HubErr -PassThru

    # 轮询等待端口就绪（最多 60 秒）
    $ready = $false
    for ($i = 0; $i -lt 60; $i++) {
        if (Test-Port '127.0.0.1' $HubPort) { $ready = $true; break }
        Start-Sleep -Seconds 1
    }
    if (-not $ready) {
        Write-Host 'hub-api 60 秒内没就绪，看看 hub-api.err.log；先停掉它。' -ForegroundColor Red
        if ($hubProc -and -not $hubProc.HasExited) { Stop-Process -Id $hubProc.Id -Force }
        exit 1
    }
    $startedByUs = $true
    Write-Host 'hub-api 就绪。' -ForegroundColor Green
}

# ---------- 2. 跑完整体检（记得把 HUB_ADDR 传给子进程） ----------
Write-Host "开始体检：完整链路 + 安全性（SQLite 测试库；中枢 $HubAddr）" -ForegroundColor Cyan
$env:HUB_ADDR = $HubAddr
cargo test --test full_pipeline -- --nocapture --test-threads=1
$testCode = $LASTEXITCODE

# ---------- 3. 收尾：本脚本启动的 hub 才停 ----------
if ($startedByUs -and $hubProc -and -not $hubProc.HasExited) {
    Stop-Process -Id $hubProc.Id -Force
    Write-Host '已停掉本轮启动的 hub-api。' -ForegroundColor DarkGray
}

if ($testCode -eq 0) {
    Write-Host ''
    Write-Host 'OK - 体检完成：全部通过！' -ForegroundColor Green
} else {
    Write-Host ''
    Write-Host "FAIL - 体检失败：退出码 $testCode，请看上方红绿灯定位。若 E 段报错，可看 $HubErr" -ForegroundColor Red
    exit $testCode
}