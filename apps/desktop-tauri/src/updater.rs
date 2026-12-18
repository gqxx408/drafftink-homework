//! 启动更新检测：匿名查询 Gitee release，比构建时间，按需下载安装包。
//!
//! 设计取舍：
//! - **按发布时间比，不按版本号比**：Gitee 上历史 release 是手发的 `v1.2.0`，
//!   CI 新产物是 `nightly-YYMMDD-N`，两套命名无法比大小；`created_at` 是
//!   唯一共同可比的时间轴（ISO8601 定长，字典序即时间序）。
//! - **构建时间编译期注入**：CI 在 build-desktop 设 `BUILD_TIME=<ISO8601>`，
//!   本地开发没设则检测直接返回 None（避免开发版天天提示更新）。
//! - **不携带任何 token**：Gitee 公开仓库 release 列表匿名可读，桌面端
//!   不该塞 API token（逆向即泄露）。
//! - 下载只写用户「下载」目录，不自动安装——老师自己双击安装，符合
//!   「提示 + 自动下载，不静默安装」的产品决策。

use serde::Serialize;

const GITEE_RELEASES: &str =
    "https://gitee.com/api/v5/repos/gqxx408/drafftink-homework/releases?per_page=30&page=1";

/// 构建时由 CI 注入（`BUILD_TIME=2026-12-17T20:00:00+08:00`）。
/// 注意：`option_env!` 在编译期展开，改 env 必须重新编译才生效。
const BUILD_TIME: Option<&str> = option_env!("BUILD_TIME");

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub tag: String,
    pub published_at: String,
    pub body: String,
    /// 适合当前平台的安装包文件名（已按 OS 挑好；无匹配则空串）。
    pub asset_name: String,
    pub asset_url: String,
    /// Gitee release 页面：附件尚未由本机补挂时，前端引导老师去这里手动下载。
    pub release_url: String,
}

#[derive(Debug, serde::Deserialize)]
struct GiteeRelease {
    tag_name: String,
    created_at: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GiteeAsset>,
}

#[derive(Debug, serde::Deserialize)]
struct GiteeAsset {
    name: String,
    browser_download_url: String,
}

/// 当前平台偏好的安装包后缀，按优先级排列。
/// macOS 的 .dmg 与 Windows 的 .msi/.exe 不会同时出现在同一台机器上，
/// 但 Linux 的 deb/rpm/AppImage 可能并存——取第一个命中的即可。
fn preferred_exts() -> &'static [&'static str] {
    #[cfg(target_os = "windows")]
    {
        &["msi", "exe"]
    }
    #[cfg(target_os = "macos")]
    {
        &["dmg"]
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        &["deb", "rpm", "appimage"]
    }
}

fn pick_asset(release: &GiteeRelease) -> Option<&GiteeAsset> {
    for ext in preferred_exts() {
        if let Some(a) = release.assets.iter().find(|a| {
            a.name
                .rsplit('.')
                .next()
                .map(|e| e.eq_ignore_ascii_case(ext))
                .unwrap_or(false)
        }) {
            return Some(a);
        }
    }
    None
}

/// 启动时调用。返回 `Some(info)` 表示有比本机更新的 release。
/// 任何网络/解析失败都吞掉返回 None——更新检测不该阻断老师打开软件。
pub async fn check_update() -> Option<UpdateInfo> {
    let build_time = BUILD_TIME?; // 本地开发没注入 → 静默跳过
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .ok()?;
    let resp = client
        .get(GITEE_RELEASES)
        .header("User-Agent", "drafftink-homework-updater")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let releases: Vec<GiteeRelease> = resp.json().await.ok()?;

    // Gitee 的 /releases 是创建时间**正序**（旧在前），取 created_at 最大的一条。
    let latest = releases
        .iter()
        .max_by(|a, b| a.created_at.cmp(&b.created_at))?;
    // 只比日期+时分秒的 ISO 前缀：Gitee 带 +08:00，构建时间可能带 Z，
    // 统一取前 19 字符（YYYY-MM-DDTHH:MM:SS）按北京时间口径比。
    let remote_stamp = &latest.created_at.chars().take(19).collect::<String>();
    let local_stamp = &build_time.chars().take(19).collect::<String>();
    if remote_stamp <= local_stamp {
        return None;
    }

    let asset = pick_asset(latest);
    Some(UpdateInfo {
        tag: latest.tag_name.clone(),
        published_at: latest.created_at.clone(),
        body: latest.body.chars().take(500).collect(),
        asset_name: asset.map(|a| a.name.clone()).unwrap_or_default(),
        asset_url: asset.map(|a| a.browser_download_url.clone()).unwrap_or_default(),
        release_url: format!(
            "https://gitee.com/gqxx408/drafftink-homework/releases/tag/{}",
            latest.tag_name
        ),
    })
}

/// 把指定安装包下载到用户下载目录，返回落盘路径。
/// 不接受任意 URL——只接受与 check_update 同仓库的 release 下载链接，
/// 防止前端被注入后借这个命令下载任意内容。
pub async fn download_update(asset_name: String, url: String) -> Result<String, String> {
    if asset_name.is_empty() || url.is_empty() {
        return Err("没有可下载的安装包".into());
    }
    if !url.starts_with("https://gitee.com/gqxx408/drafftink-homework/releases/download/") {
        return Err("下载地址不在受信任的 Gitee release 路径下".into());
    }
    // 文件名只允许 basename，去掉任何路径成分，避免写 escaping。
    let safe_name = std::path::Path::new(&asset_name)
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "安装包文件名非法".to_string())?;
    if safe_name != asset_name {
        return Err("安装包文件名非法".into());
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .build()
        .map_err(|e| format!("创建下载客户端失败：{e}"))?;
    let resp = client
        .get(&url)
        .header("User-Agent", "drafftink-homework-updater")
        .send()
        .await
        .map_err(|e| format!("下载失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载失败：HTTP {}", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| format!("读取安装包失败：{e}"))?;

    // 不引 dirs crate：Windows 用 USERPROFILE，其余用 HOME，拼 Downloads。
    // 用户改过「下载」位置（OneDrive 重定向等）时会落到默认路径，可接受——
    // 路径会回传给前端展示，老师一眼能看到文件在哪。
    let home = if cfg!(windows) {
        std::env::var("USERPROFILE").ok()
    } else {
        std::env::var("HOME").ok()
    }
    .ok_or_else(|| "找不到用户主目录".to_string())?;
    let dir = std::path::Path::new(&home).join("Downloads");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建下载目录失败：{e}"))?;
    let path = dir.join(safe_name);
    std::fs::write(&path, &bytes).map_err(|e| format!("写入安装包失败：{e}"))?;
    Ok(path.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_prefix_compares_as_time() {
        assert!("2026-12-17T10:00:00" < "2026-12-17T10:00:01");
        assert!("2026-12-17T23:59:59" < "2026-12-18T00:00:00");
    }

    #[test]
    fn preferred_exts_non_empty() {
        assert!(!preferred_exts().is_empty());
    }
}
