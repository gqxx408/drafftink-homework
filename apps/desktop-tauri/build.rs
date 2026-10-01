// Tauri v2 构建脚本：嵌入前端 dist、生成上下文代码、Windows 资源（图标/版本信息）。
// 注：在缺少 Windows SDK（rc.exe）的沙箱里编译会被资源编译卡住；本地真机构建时正常。
// 若需要在无 rc.exe 环境做 `cargo check`，可临时把本文件替换为 `fn main() {}`。
fn main() {
    tauri_build::build()
}
