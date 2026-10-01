//! 首次启动向导：新老师第一次打开软件时，选一次"这台软件怎么用"。
//!
//! 只剩两个选项（学校没有集中服务器，谁当服务器那套已经作废）：
//!   - **📱 单机模式**：不组网，数据与预警全在本机；
//!   - **🔗 局域网同步（推荐）**：和同事的电脑自动发现、按班级同步，不用填 IP。
//!
//! 选完点"确定开始"，配置写进 `./data/config.json`，以后切换改那份文件重开软件。

use crate::config::{Config, HubMode};

/// 向导目前停在哪个选项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WizardChoice {
    Standalone,
    P2P,
}

/// 首次启动向导的临时状态。
#[derive(Debug, Clone)]
pub struct FirstRunWizard {
    pub choice: WizardChoice,
    /// 校验提示
    pub error: Option<String>,
}

impl Default for FirstRunWizard {
    /// 默认落在 P2P：多设备/多老师协作是主线用法。
    fn default() -> Self {
        Self::new()
    }
}

impl FirstRunWizard {
    pub fn new() -> Self {
        // 默认推荐 P2P：多设备/多老师协作是主线用法。
        Self {
            choice: WizardChoice::P2P,
            error: None,
        }
    }

    /// 画整个向导弹窗；返回 `Some(Config)` 表示老师点"确定开始"。
    pub fn show(&mut self, ctx: &egui::Context) -> Option<Config> {
        let mut out: Option<Config> = None;
        egui::Window::new("首次使用向导")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label("这台电脑怎么用？（以后可在 ./data/config.json 里改）");
                ui.add_space(8.0);

                ui.selectable_value(
                    &mut self.choice,
                    WizardChoice::P2P,
                    "🔗 与同事的电脑同步（局域网自动发现，推荐）",
                );
                ui.selectable_value(
                    &mut self.choice,
                    WizardChoice::Standalone,
                    "📱 只用我自己（单机，不联网）",
                );

                ui.add_space(8.0);
                match self.choice {
                    WizardChoice::P2P => {
                        ui.label("同一局域网里的同事电脑会自动互相发现，不用填 IP。");
                        ui.label("只同步你教的班级；同事教的班你看不到，也发不出去。");
                        ui.label("找不到同事也不影响使用——本机数据与预警照常。");
                        ui.label("首次启动会在 data/ 下生成身份密钥（identity.key），别外传。");
                    }
                    WizardChoice::Standalone => {
                        ui.label("数据只保存在本机，预警由本机自己算。");
                    }
                }

                if let Some(err) = &self.error {
                    ui.colored_label(egui::Color32::from_rgb(220, 38, 38), err);
                }

                ui.add_space(10.0);
                if ui.button("确定开始").clicked() {
                    out = Some(self.build_config());
                }
            });
        out
    }

    /// 把向导上的选择变成一份 `Config`（两种模式都不需要额外输入，不会校验失败）。
    fn build_config(&self) -> Config {
        Config {
            hub_mode: match self.choice {
                WizardChoice::Standalone => HubMode::Standalone,
                WizardChoice::P2P => HubMode::P2P,
            },
            sync_folder: None,
            grade_thresholds: crate::config::GradeThresholds::default(),
        }
    }
}
