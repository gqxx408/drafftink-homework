//! 构建脚本：给 Windows exe 嵌入图标与版本信息。
//!
//! 图标源：`assets/app.ico`（16–256 全尺寸）。其余平台这里什么都不做。
//! 若换图标/版本号，改这里 + 重新 `cargo build --release` 即可生效。

fn main() {
    if std::env::var("CARGO_CFG_WINDOWS").is_err() {
        return; // 非 Windows：无事发生
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/app.ico");
    res.set("FileDescription", "作业统计系统");
    res.set("ProductName", "作业统计系统");
    res.set("FileVersion", env!("CARGO_PKG_VERSION"));
    res.set("ProductVersion", env!("CARGO_PKG_VERSION"));
    res.set("OriginalFilename", "hw-tracker.exe");
    res.compile()
        .expect("嵌入 Windows 资源失败：需要 rc.exe（随 Visual Studio Build Tools / Windows SDK 提供）");
}
