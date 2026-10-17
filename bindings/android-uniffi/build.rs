//! 生成 Kotlin 绑定。
//!
//! ## 为什么需要这个文件
//!
//! 本项目用 **proc-macro 模式**（`#[derive(uniffi::Record)]` /
//! `#[uniffi::export]`），接口契约写在 Rust 源码里，没有 `.udl` 文件。
//! uniffi 0.32 对应的生成入口是 [`uniffi_bindgen::BindgenLoader`]：
//! 它从**已编译的库**里读出元数据（`--library` 模式），而不是解析 UDL。
//!
//! ⚠️ uniffi 0.32 **没有** `uniffi_bindgen_main!` 宏（我查过
//! `uniffi_macros-0.32.0/src/lib.rs` 的导出列表，没有它）——
//! 网上旧教程里的写法在0.32 已经不成立。
//!
//! ## 时序
//!
//! build.rs 由 cargo 在**编译 lib 之前**运行，但生成绑定需要**已编译的库**
//! 才能读元数据。所以正确顺序是：
//! ```text
//!   cargo build   →  先编出 .so/rlib
//!                 →  再单独跑 build.rs（由 rerun-if-changed 触发）
//! ```
//! 这就是本脚本不能在第一次 `cargo build` 时就产出 .kt 的原因。
//! 实际工程里的常规做法（也是 uniffi 文档的做法）是把生成放在
//! **build 之后的显式步骤**，或用 `uniffi-bindgen` CLI。

use std::path::{Path, PathBuf};

/// Kotlin 绑定输出目录（相对 crate 根）。
///
/// 指向仓库内的 Android 工程，生成的 `.kt` 直接进`src/main/java/...`，
/// 免去手工搬运。
const KOTLIN_OUT: &str = "gen/android";

fn main() {
    let crate_name = "homework_android_uniffi";
    let manifest_dir =
        std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR 未设置");

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/lib.rs");
    println!("cargo:rerun-if-changed=src/types.rs");
    println!("cargo:rerun-if-changed=src/core.rs");

    let out_dir = PathBuf::from(&manifest_dir).join(KOTLIN_OUT);
    std::fs::create_dir_all(&out_dir).expect("建 Kotlin 输出目录失败");

    // 找已编译的库。cargo 会在 build.rs 运行前后移动 target 目录，
    // 所以优先用 OUT_DIR 里的路径（即本 crate 的 build 产物目录）。
    let lib_path = match find_built_lib(&manifest_dir, crate_name) {
        Some(p) => p,
        None => {
            // 首次构建时库还不存在——这是**正常**的，不是错误。
            // 打印一行提示让用户知道要跑第二步，别panic。
            println!(
                "cargo:warning=未找到已编译的 {crate_name} 库，跳过 Kotlin 绑定生成。\n\
                 请在 cargo build 之后运行：\n  \
                 cargo run --bin gen-kotlin\n\
                 （或用 scripts/build-android.sh，它会自动做两步）"
            );
            return;
        }
    };

    // ⚠️ build.rs 由 cargo 在**编译 lib 之前**运行，而生成绑定需要
    // **已编译的 lib** 才能读出元数据。所以第一次 `cargo build` 时
    // 这里读到的要么是「没有库」，要么是**上一次的**旧元数据。
    //
    // 这个死结的正解是把生成放到显式的第二步（见 scripts/build-android.sh）：
    //   cargo build --lib        # 1) 先编出 lib
    //   touch build.rs && cargo build   # 2) 再触发本脚本读新元数据
    //
    // 但为了让 `scripts/build-android.sh` 能自动重试一次，
    // 这里失败时**只警告不panic** —— 否则 cargo 根本走不到第二步。
    // ⚠️ 刻意不用 panic：panic 会让 cargo 中断，
    // 开发者看到的就��「构建失败」而看不到「该跑第二步」这个真实原因。
    if let Err(e) = generate_kotlin(&lib_path, &out_dir) {
        println!(
            "cargo:warning=Kotlin 绑定生成失败（通常是元数据未更新）：{e:#}\n\
             请跑 scripts/build-android.sh，它会自动做两步构建。"
        );
        return;
    }
    println!("cargo:warning=Kotlin 绑定已生成到 {KOTLIN_OUT}");
}

/// 生成 Kotlin 绑定。
///
/// 用 uniffi 0.32 的**统一入口** [`uniffi_bindgen::bindings::generate`]：
/// - `kotlin` 模块本身是**私有**的（`mod kotlin;`，不是 `pub mod`），
///   所以拿不到 `KotlinBindingGenerator`；只能通过 `TargetLanguage::Kotlin`分发；
/// - `source` 传**已编译的库文件**即 proc-macro 模式
///   （传 `.udl` 才是 UDL 模式）。
fn generate_kotlin(lib_path: &Path, out_dir: &Path) -> anyhow::Result<()> {
    use uniffi_bindgen::bindings::{GenerateOptions, TargetLanguage, generate};

    // uniffi_bindgen 0.32 用 camino 的 Utf8PathBuf（只接受 UTF-8 路径）。
    // 我们的路径来自 CARGO_MANIFEST_DIR / OUT_DIR，本身就是 UTF-8；
    // 转换失败要**显式报错**而不是回落当前目录（那会把文件写错地方）。
    let to_utf8 = |p: &Path| -> anyhow::Result<camino::Utf8PathBuf> {
        camino::Utf8PathBuf::from_path_buf(p.to_path_buf()).map_err(|bad| {
            anyhow::anyhow!(
                "路径不是合法 UTF-8（uniffi_bindgen 0.32 只接受 Utf8Path）：{}",
                bad.display()
            )
        })
    };

    generate(GenerateOptions {
        languages: vec![TargetLanguage::Kotlin],
        source: to_utf8(lib_path)?,
        out_dir: to_utf8(out_dir)?,
        // 不跑外部格式化器：Kotlin 的 ktlint/ktfmt 不一定装了，
        // 缺了就该「生成成功但没格式化」，而不是构建失败。
        format: false,
        // ⚠️ crate_filter 要的是**库名**（下划线），不是 package 名（连字符）。
        // 写错会让元数据一个都加载不到，然后报 `Unknown namespace`——
        // 那个报错完全看不出是这个参数错了。
        crate_filter: Some("homework_android_uniffi".into()),
        // 依赖里的外部类型不需要解析：本 crate 的 FFI 类型全在本地定义。
        metadata_no_deps: true,
        config_override: None,
    })
}

/// 找已编译的 `.so` / `rlib` / `dylib`。
///
/// 顺序：先 OUT_DIR（cargo 权威路径），再 target/{profile}/。
fn find_built_lib(manifest_dir: &str, crate_name: &str) -> Option<PathBuf> {
    // cargo 把 crate 名里的 `-` 换成 `_` 作为文件名
    let file_stem = crate_name.replace('-', "_");
    let exts = if cfg!(target_os = "windows") {
        ["dll", "rlib"]
    } else if cfg!(target_os = "macos") {
        ["dylib", "rlib"]
    } else {
        ["so", "rlib"]
    };

    // 1) OUT_DIR 的父目录 = target/<profile>/build/<crate>-<hash>/out
    //    真正的产物在target/<profile>/deps/，故从 OUT_DIR 往上找。
    if let Ok(out_dir) = std::env::var("OUT_DIR") {
        let mut p = PathBuf::from(&out_dir);
        while p.file_name().is_some() {
            let deps = p.join("deps");
            for ext in exts {
                if let Some(f) = find_newest(&deps, &format!("{file_stem}.{ext}")) {
                    return Some(f);
                }
                // unix 下 cdylib 在 deps/ 里也可能带 hash 前缀
                if let Some(f) = find_by_prefix(&deps, &file_stem, ext) {
                    return Some(f);
                }
            }
            if !p.pop() {
                break;
            }
        }
    }

    // 2) 兜底：target/{profile,debug,release}/
    for profile in ["release", "debug", ""] {
        for sub in ["deps", ""] {
            let dir = PathBuf::from(manifest_dir).join("target").join(profile).join(sub);
            for ext in exts {
                if let Some(f) = find_newest(&dir, &format!("{file_stem}.{ext}")) {
                    return Some(f);
                }
                if let Some(f) = find_by_prefix(&dir, &file_stem, ext) {
                    return Some(f);
                }
            }
        }
    }
    None
}

fn find_newest(dir: &Path, name: &str) -> Option<PathBuf> {
    let p = dir.join(name);
    if p.exists() {
        Some(p)
    } else {
        None
    }
}

/// 找 `lib<stem>*.{ext}`（unix cdylib 通常是 `libxxx.so`）。
fn find_by_prefix(dir: &Path, stem: &str, ext: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let hit = name == format!("lib{stem}.{ext}")
            || (name.starts_with(&format!("lib{stem}-")) && name.ends_with(&format!(".{ext}")))
            || (name.starts_with(stem) && name.ends_with(&format!(".{ext}")));
        if !hit {
            continue;
        }
        // 取最新的：cargo 会留旧产物，用旧元数据生成会得到过期绑定
        if let Ok(md) = e.metadata() {
            if let Ok(t) = md.modified() {
                if best.as_ref().map(|(bt, _)| t > *bt).unwrap_or(true) {
                    best = Some((t, e.path()));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}
