#!/usr/bin/env python3
"""GitHub Release 资产下载器（Range 分段并发 + 阶梯降级，纯标准库）。

用法：
    python github_asset_downloader.py <url> <expect_size> <output> [threads]

设计：
- 直链支持 Range（实测 206），分成 N 段并发下载提速；
- **阶梯降级**：并发段经常被 GitHub 限流断连（Remote end closed / SSL EOF），
  这时自动把段数减半重试，直到 1 段（单线程保底，慢但稳）。
- 每段独立写 .partN，失败只重试该段；全部成功后顺序拼接 + 校验总大小；
- 不依赖 requests/aiohttp，只用 urllib（Windows Git Bash 也有 python3/python）。
"""

import os
import sys
import threading
import time
import urllib.request

CHUNK_RETRY = 2
TIMEOUT = 180


def fetch_range(url: str, start: int, end: int, dest: str, idx: int, errors: list) -> None:
    """下载 [start, end] 字节区间到 dest（含端点）。失败记录到 errors。"""
    last = ""
    for attempt in range(1, CHUNK_RETRY + 1):
        try:
            # 每次请求新建 header；Connection: close 避免复用被 GitHub 断掉的连接
            req = urllib.request.Request(
                url,
                headers={
                    "Range": f"bytes={start}-{end}",
                    "User-Agent": "drafftink-asset-downloader",
                    "Connection": "close",
                },
            )
            with urllib.request.urlopen(req, timeout=TIMEOUT) as resp:
                if resp.status != 206:
                    raise RuntimeError(f"段 {idx} 期望 206，实际 {resp.status}")
                data = resp.read()
            want = end - start + 1
            if len(data) != want:
                raise RuntimeError(f"段 {idx} 长度 {len(data)} != {want}")
            with open(dest, "wb") as f:
                f.write(data)
            return
        except Exception as e:  # noqa: BLE001 - 任何失败都记录并重试该段
            last = str(e)
            if attempt < CHUNK_RETRY:
                time.sleep(2 * attempt)
    errors.append(f"段 {idx} 失败（{start}-{end}）：{last}")


def try_parallel(url: str, expect: int, output: str, threads: int) -> tuple[bool, str]:
    """尝试用 threads 段下载。成功返回 (True, '')，失败返回 (False, 原因)。"""
    chunk = (expect + threads - 1) // threads
    parts: list[tuple[int, int, str]] = []
    for i in range(threads):
        start = i * chunk
        end = min(start + chunk - 1, expect - 1)
        if start > end:
            break
        parts.append((start, end, f"{output}.part{i}"))

    errors: list[str] = []
    workers = []
    for i, (start, end, dest) in enumerate(parts):
        t = threading.Thread(
            target=fetch_range, args=(url, start, end, dest, i, errors), daemon=True
        )
        t.start()
        workers.append(t)
    for t in workers:
        t.join()

    # 无论成功失败都清理本轮分片，保证降级时不会有上一轮的脏数据
    def cleanup() -> None:
        for _, _, dest in parts:
            try:
                os.remove(dest)
            except OSError:
                pass
        try:
            os.remove(f"{output}.joining")
        except OSError:
            pass

    if errors:
        cleanup()
        return False, errors[0]

    tmp = f"{output}.joining"
    try:
        with open(tmp, "wb") as out:
            for _, _, dest in parts:
                with open(dest, "rb") as f:
                    out.write(f.read())
        actual = os.path.getsize(tmp)
        if actual != expect:
            cleanup()
            return False, f"大小校验失败：{actual} != {expect}"
        os.replace(tmp, output)
    except Exception as e:  # noqa: BLE001
        cleanup()
        return False, f"拼接失败：{e}"

    cleanup()  # 删分片；output 已就位不受影响
    return True, ""


def main() -> int:
    if len(sys.argv) < 4:
        print("用法: github_asset_downloader.py <url> <expect_size> <output> [threads]", file=sys.stderr)
        return 2
    url = sys.argv[1]
    expect = int(sys.argv[2])
    output = sys.argv[3]
    threads = int(sys.argv[4]) if len(sys.argv) > 4 else 8
    threads = max(1, min(threads, 32))

    if expect <= 0:
        print("期望大小必须 > 0", file=sys.stderr)
        return 2

    # 阶梯降级：threads → threads/2 → ... → 1
    level = threads
    while level >= 1:
        print(f"  → 尝试 {level} 段下载…", file=sys.stderr)
        ok, reason = try_parallel(url, expect, output, level)
        if ok:
            print(f"✅ 下载完成（{level} 段）：{os.path.basename(output)} {expect} bytes")
            return 0
        print(f"  ⚠️ {level} 段失败：{reason}；降级重试", file=sys.stderr)
        if level == 1:
            break
        level = max(1, level // 2)
        time.sleep(3)

    print(f"❌ 所有并发级别均失败：{os.path.basename(output)}", file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())
