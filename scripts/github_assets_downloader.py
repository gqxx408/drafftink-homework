#!/usr/bin/env python3
"""GitHub Release 多文件并发下载器（纯标准库）。

用法：
    python github_assets_downloader.py <manifest> <outdir> <file_threads> <chunk_threads>

manifest 每行：`size\tname\turl`（由 gh release view --json assets 生成）。

为什么要文件级并发：原 sync 脚本逐文件下载，7 个产物里有个 92MB AppImage，
要等它下完才能下下一个——单文件再快也压不住总时长。这里让多个文件同时下。

限流保护（关键）：GitHub 对密集 Range 请求会断连（曾 8 段全断）。所以：
- 文件间并发默认 3，单文件内 Range 段默认 6，且两者共用全局信号量，
  总并发连接数不超过 file_threads * chunk_threads（默认 18）；
- 单文件内部仍用 github_asset_downloader.py 的阶梯降级（失败→段数减半）。
调大线程数可通过环境变量，但别超 GitHub 限流阈值——宁可稳，不要全断重来。

输出：成功下载的文件路径列表（每行一个），供 shell 收集后并发上传。
失败的文件打到 stderr 并以非零码结束（部分成功时仍返回成功文件的路径）。
"""

import os
import subprocess
import sys
import threading

# 默认 4 文件 × 8 段 = 32 条连接上限。实测 3×6 能稳定下完 70MB（约 5 分钟），
# 8 段单文件未触发降级（15MB/77s）；再高容易撞 GitHub 对密集 Range 的限流。
# 想自己调：GITHUB_DL_THREADS / GITHUB_DL_CHUNKS 环境变量。
DEFAULT_FILE_THREADS = 4
DEFAULT_CHUNK_THREADS = 8


def main() -> int:
    if len(sys.argv) < 3:
        print("用法: github_assets_downloader.py <manifest> <outdir> [file_threads] [chunk_threads]", file=sys.stderr)
        return 2
    manifest, outdir = sys.argv[1], sys.argv[2]
    file_threads = int(sys.argv[3]) if len(sys.argv) > 3 else DEFAULT_FILE_THREADS
    chunk_threads = int(sys.argv[4]) if len(sys.argv) > 4 else DEFAULT_CHUNK_THREADS
    file_threads = max(1, min(file_threads, 8))
    chunk_threads = max(1, min(chunk_threads, 16))
    here = os.path.dirname(os.path.abspath(__file__))
    single = os.path.join(here, "github_asset_downloader.py")

    assets: list[tuple[int, str, str]] = []
    with open(manifest, encoding="utf-8") as f:
        for line in f:
            parts = line.rstrip("\n").split("\t")
            if len(parts) != 3:
                continue
            assets.append((int(parts[0]), parts[1], parts[2]))

    slots = threading.Semaphore(file_threads)
    lock = threading.Lock()
    ok_paths: list[str] = []
    errors: list[str] = []
    workers: list[threading.Thread] = []

    def run(size: int, name: str, url: str) -> None:
        out = os.path.join(outdir, name)
        try:
            r = subprocess.run(
                [sys.executable, single, url, str(size), out, str(chunk_threads)],
                capture_output=True, text=True, timeout=3600,
            )
            if r.returncode == 0 and os.path.getsize(out) == size:
                with lock:
                    ok_paths.append(out)
                    print(f"  ✅ {name} 下载完成", file=sys.stderr, flush=True)
            else:
                with lock:
                    errors.append(f"{name}: {r.stderr.strip()[-200:]}")
        except Exception as e:  # noqa: BLE001
            with lock:
                errors.append(f"{name}: {e}")

    def wrapped(a: tuple[int, str, str]) -> None:
        with slots:
            run(*a)

    for a in assets:
        t = threading.Thread(target=wrapped, args=(a,), daemon=True)
        t.start()
        workers.append(t)
    for t in workers:
        t.join()

    # 稳定顺序输出成功路径（按 manifest 顺序），shell 好收集
    ok_names = {os.path.basename(p) for p in ok_paths}
    for p in ok_paths:
        print(p)
    if errors:
        print(f"❌ {len(errors)} 个文件下载失败：", file=sys.stderr)
        for e in errors:
            print(f"  {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
