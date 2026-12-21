#!/usr/bin/env python3
"""Gitee Release 附件并发上传器（纯标准库，urllib + multipart）。

用法：
    python gitee_asset_uploader.py <api_base> <release_id> <token> <threads> <file>...

为什么并发：原脚本逐个上传，7 个安装包串行 + 每个最长 1800s，
慢的时候要半天。Gitee 的 attach_files 对不同文件互不干扰，并发 4 路
能把总耗时压到最慢单个文件的级别。

幂等：调用方（sync-gitee-assets.sh）已先查服务端已有附件并跳过同名同大小，
本脚本只负责上传「确实需要传」的文件。

失败处理：单个附件失败重试 2 次（Gitee attach_files 不支持断点续传，
但整体重试一个文件是安全的——只要服务端没成功就不会有重复附件）；
全部结束后返回非零码，让 shell 按失败处理。
"""

import os
import sys
import threading
import time
import urllib.request
import uuid

RETRY = 2
TIMEOUT = 1800


def upload_one(api: str, rid: str, token: str, path: str, errors: list, lock: threading.Lock) -> None:
    name = os.path.basename(path)
    boundary = f"----drafftink{uuid.uuid4().hex}"
    # multipart 头 + 文件二进制 + 结束边界，全部在内存里拼（安装包 ≤100MB，可接受）
    with open(path, "rb") as f:
        payload = f.read()
    body = (
        f"--{boundary}\r\n"
        f'Content-Disposition: form-data; name="access_token"\r\n\r\n{token}\r\n'
        f"--{boundary}\r\n"
        f'Content-Disposition: form-data; name="file"; filename="{name}"\r\n'
        f"Content-Type: application/octet-stream\r\n\r\n"
    ).encode("utf-8") + payload + f"\r\n--{boundary}--\r\n".encode("utf-8")

    last = ""
    for attempt in range(1, RETRY + 1):
        try:
            req = urllib.request.Request(
                f"{api}/releases/{rid}/attach_files",
                data=body,
                headers={"Content-Type": f"multipart/form-data; boundary={boundary}"},
                method="POST",
            )
            with urllib.request.urlopen(req, timeout=TIMEOUT) as resp:
                code = resp.status
            if code in (200, 201):
                with lock:
                    print(f"  ✅ 已上传：{name}", flush=True)
                return
            last = f"HTTP {code}"
        except Exception as e:  # noqa: BLE001
            last = str(e)
        if attempt < RETRY:
            time.sleep(3 * attempt)

    with lock:
        print(f"  ❌ 上传失败：{name}（{last}）", file=sys.stderr, flush=True)
        errors.append(name)


def main() -> int:
    if len(sys.argv) < 6:
        print(
            "用法: gitee_asset_uploader.py <api_base> <release_id> <token> <threads> <file>...",
            file=sys.stderr,
        )
        return 2
    api, rid, token = sys.argv[1], sys.argv[2], sys.argv[3]
    threads = max(1, min(int(sys.argv[4]), 8))
    files = sys.argv[5:]
    if not files:
        return 0

    errors: list[str] = []
    lock = threading.Lock()
    slots = threading.Semaphore(threads)
    workers = []

    def wrapped(path: str) -> None:
        with slots:
            upload_one(api, rid, token, path, errors, lock)

    for path in files:
        t = threading.Thread(target=wrapped, args=(path,), daemon=True)
        t.start()
        workers.append(t)
    for t in workers:
        t.join()

    if errors:
        print(f"❌ {len(errors)} 个附件上传失败：{', '.join(errors)}", file=sys.stderr)
        return 1
    print(f"✅ {len(files)} 个附件全部上传完成")
    return 0


if __name__ == "__main__":
    sys.exit(main())
