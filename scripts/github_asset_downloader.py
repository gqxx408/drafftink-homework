#!/usr/bin/env python3
"""GitHub Release 资产并发下载器（Range 分段，纯标准库）。

用法：
    python github_asset_downloader.py <url> <expect_size> <output> [threads]

为什么需要：国内直连 GitHub release 单线程常只有几十 KB/s；
直链支持 Range（实测 206），分成多段并发能显著提速。

设计：
- 每段独立请求写 .partN，全部成功后按顺序拼接，最后校验总大小；
- 某段失败只重试该段，不重下整个文件；
- 校验失败 / 段数不对 → 非零退出，调用方按「下载失败」处理；
- 不依赖 requests/aiohttp，只用 urllib（Windows Git Bash 也有 python3/python）。
"""

import os
import sys
import threading
import time
import urllib.error
import urllib.request

CHUNK_RETRY = 3
TIMEOUT = 120


def fetch_range(url: str, start: int, end: int, dest: str, idx: int, errors: list) -> None:
    """下载 [start, end] 字节区间到 dest（含端点）。失败记录到 errors。"""
    req = urllib.request.Request(
        url,
        headers={
            "Range": f"bytes={start}-{end}",
            "User-Agent": "drafftink-asset-downloader",
        },
    )
    last = ""
    for attempt in range(1, CHUNK_RETRY + 1):
        try:
            with urllib.request.urlopen(req, timeout=TIMEOUT) as resp:
                # 服务器若忽略 Range 返回 200，说明整文件来了——只接受 206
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

    if errors:
        for e in errors:
            print(f"❌ {e}", file=sys.stderr)
        return 1

    # 顺序拼接
    tmp = f"{output}.joining"
    with open(tmp, "wb") as out:
        for _, _, dest in parts:
            with open(dest, "rb") as f:
                out.write(f.read())
    actual = os.path.getsize(tmp)
    if actual != expect:
        print(f"❌ 大小校验失败：{actual} != {expect}", file=sys.stderr)
        return 1
    os.replace(tmp, output)
    for _, _, dest in parts:
        try:
            os.remove(dest)
        except OSError:
            pass
    print(f"✅ 下载完成（{threads} 段并发）：{os.path.basename(output)} {actual} bytes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
