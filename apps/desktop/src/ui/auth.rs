//! 登录 / 注册窗口：程序启动后、真正进入老师的数据之前，先在这里验明身份。
//!
//! 大白话：一打开软件先弹一个“登录/注册”小窗。登录要账号密码，注册多一个“显示名”。
//! 提交后通过 `app.send_command` 把 `DbCommand::LoginUser / RegisterUser` 丢给后台去做，
//! 结果（`DbEvent::Login*/Register*`）由 app.rs 里的 `update()` 接住，设置 `current_user`。

use crate::app::MyApp;
use crate::commands::DbCommand;
use eframe::egui;

/// 账号阶段目前在“登录”还是“注册”。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMode {
    Login,
    Register,
}

/// 渲染整块登录/注册界面（居中一张卡片）。
/// 返回前会读取用户输入，有提交则通过通道把命令下给后台 worker。
pub fn render_auth(ctx: &egui::Context, app: &mut MyApp) {
    // 先读出当前模式，避免闭包里同时借用 app 的可变与不可变字段造成冲突
    let mode = app.auth_mode;
    let mut submitted: Option<DbCommand> = None;
    let username = app.auth_username.clone();
    let password = app.auth_password.clone();
    let display_name = app.auth_display_name.clone();

    egui::CentralPanel::default().show(ctx, |ui| {
        egui::Frame::none()
            .fill(egui::Color32::from_rgb(248, 250, 254))
            .rounding(egui::Rounding::same(16.0))
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(210, 218, 235)))
            .inner_margin(egui::Margin::same(32.0))
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("📚 作业统计系统").size(26.0).strong());
                    ui.add_space(4.0);
                    ui.weak(if mode == AuthMode::Login {
                        "老师，欢迎回来 👋"
                    } else {
                        "创建你的老师账号"
                    });
                    ui.add_space(20.0);

                    // 显示名只在注册时出现
                    if mode == AuthMode::Register {
                        ui.horizontal(|ui| {
                            ui.label("显示名");
                            let mut name = app.auth_display_name.clone();
                            ui.text_edit_singleline(&mut name);
                            app.auth_display_name = name;
                        });
                        ui.add_space(8.0);
                    }

                    ui.horizontal(|ui| {
                        ui.label("用户名");
                        let mut uname = app.auth_username.clone();
                        ui.text_edit_singleline(&mut uname);
                        app.auth_username = uname;
                    });
                    ui.add_space(8.0);

                    ui.horizontal(|ui| {
                        ui.label("密　码");
                        let mut pass = app.auth_password.clone();
                        ui.add(egui::TextEdit::singleline(&mut pass).password(true));
                        app.auth_password = pass;
                    });
                    ui.add_space(8.0);

                    // 提交按钮：先确认名字非空，再把命令装进 submitted，闭包结束后统一发
                    if ui
                        .add_sized(
                            [ui.available_width(), 34.0],
                            egui::Button::new(if mode == AuthMode::Login {
                                "登 录"
                            } else {
                                "注 册"
                            }),
                        )
                        .clicked()
                    {
                        if username.trim().is_empty() || password.is_empty() {
                            app.auth_error = Some("请输入用户名和密码".to_string());
                        } else if mode == AuthMode::Register && display_name.trim().is_empty() {
                            app.auth_error = Some("请填写显示名".to_string());
                        } else {
                            submitted = Some(match mode {
                                AuthMode::Login => DbCommand::LoginUser {
                                    username: username.trim().to_string(),
                                    password,
                                },
                                AuthMode::Register => DbCommand::RegisterUser {
                                    username: username.trim().to_string(),
                                    password,
                                    display_name: display_name.trim().to_string(),
                                },
                            });
                        }
                    }

                    // 错误红字
                    if let Some(err) = &app.auth_error {
                        ui.add_space(8.0);
                        ui.colored_label(egui::Color32::from_rgb(210, 60, 60), format!("⚠ {err}"));
                    }

                    ui.add_space(12.0);

                    // 底部切换链接：登录 ↔ 注册
                    let toggle = if mode == AuthMode::Login {
                        "还没有账号？点这里注册"
                    } else {
                        "已有账号？点这里登录"
                    };
                    if ui.link(toggle).clicked() {
                        app.auth_mode = if mode == AuthMode::Login {
                            AuthMode::Register
                        } else {
                            AuthMode::Login
                        };
                        app.auth_error = None;
                    }
                });
            });
    });

    // 闭包结束、借用也结束了，再把命令发出去
    if let Some(cmd) = submitted {
        app.send_command(cmd);
    }
}