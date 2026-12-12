//! HubClient：封装对 hub-api REST 服务的 HTTP 调用（reqwest + JWT）。
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow};
use reqwest::{Client, Method};

use hub_core::auth::claims_from_token_unverified;
use hub_core::models::{
    DocId, DomainEvent, StudentId, StudentProfile, Subject, TeacherNote, UserId, Warning,
};
use hub_core::rules::WarningRule;

/// 校本数据流通中枢的 REST 客户端。
#[derive(Clone)]
pub struct HubClient {
    base_url: String,
    token: Arc<Mutex<String>>,
    /// 登录后从 JWT `sub` 声明确认的用户 id（用于填充事件 author）。
    user_id: Arc<Mutex<String>>,
    client: Client,
}

impl HubClient {
    /// 创建客户端，传入服务基地址与初始 token（可随后用 login 更新）。
    pub fn new(base_url: &str, token: &str) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            token: Arc::new(Mutex::new(token.to_string())),
            user_id: Arc::new(Mutex::new(String::new())),
            client: Client::new(),
        }
    }

    /// 服务基地址（已去掉尾部 `/`）。供实现端口的 driver 拼路径用。
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// 底层 HTTP 客户端（共享，含 rustls 栈）。driver 用它发端口专属请求，
    /// 避免把 `HubClient` 变成包办一切的上帝对象。
    pub fn http_client(&self) -> &Client {
        &self.client
    }

    /// 当前使用的 token。
    pub fn current_token(&self) -> String {
        self.token.lock().unwrap().clone()
    }

    /// 当前登录用户 id（登录前为空串）。
    pub fn current_user_id(&self) -> String {
        self.user_id.lock().unwrap().clone()
    }

    /// 构造带鉴权头的请求。
    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let token = self.token.lock().unwrap().clone();
        self.client
            .request(method, format!("{}{}", self.base_url, path))
            .bearer_auth(token)
    }

    /// 登录并保存返回的 JWT（后续所有请求自动携带）。
    pub async fn login(&self, username: &str, password: &str) -> Result<String> {
        let resp = self
            .client
            .post(format!("{}/api/auth/login", self.base_url))
            .json(&serde_json::json!({ "username": username, "password": password }))
            .send()
            .await?
            .error_for_status()?;
        let body: serde_json::Value = resp.json().await?;
        let token = body["token"]
            .as_str()
            .ok_or_else(|| anyhow!("login response missing token"))?
            .to_string();
        self.adopt_token(&token);
        Ok(token)
    }

    /// 开放注册并保存返回的 JWT（注册即登录，与桌面单机体验一致）。
    /// 服务端开放注册有频率限制；冲突/校验失败由 `error_for_status` 转成 Err。
    pub async fn register(&self, username: &str, password: &str, display_name: &str) -> Result<String> {
        let resp = self
            .client
            .post(format!("{}/api/auth/register", self.base_url))
            .json(&serde_json::json!({
                "username": username,
                "password": password,
                "displayName": display_name,
            }))
            .send()
            .await?
            .error_for_status()?;
        let body: serde_json::Value = resp.json().await?;
        let token = body["token"]
            .as_str()
            .ok_or_else(|| anyhow!("register response missing token"))?
            .to_string();
        self.adopt_token(&token);
        Ok(token)
    }

    /// 保存 JWT 并从载荷读出 sub（仅读声明不校验签名——真正的校验在服务端中间件）。
    fn adopt_token(&self, token: &str) {
        *self.token.lock().unwrap() = token.to_string();
        let uid = claims_from_token_unverified(token)
            .map(|c| c.sub)
            .unwrap_or_default();
        *self.user_id.lock().unwrap() = uid;
    }

    /// 保存一条教师备注。
    pub async fn save_note(&self, student_id: &str, note: TeacherNote) -> Result<()> {
        self.request(
            Method::POST,
            &format!("/api/students/{student_id}/notes"),
        )
        .json(&note)
        .send()
        .await?
        .error_for_status()?;
        Ok(())
    }

    /// 获取学生档案。
    pub async fn get_profile(&self, student_id: &str) -> Result<StudentProfile> {
        let resp = self
            .request(Method::GET, &format!("/api/students/{student_id}/profile"))
            .send()
            .await?
            .error_for_status()?;
        Ok(resp.json().await?)
    }

    /// 获取警告列表，status 支持 "Open"/"Acknowledged"/"Resolved"。
    pub async fn get_warnings(&self, status: Option<&str>) -> Result<Vec<Warning>> {
        let mut req = self.request(Method::GET, "/api/warnings");
        if let Some(s) = status {
            req = req.query(&[("status", s)]);
        }
        let resp = req.send().await?.error_for_status()?;
        Ok(resp.json().await?)
    }

    /// 确认一条警告。
    pub async fn acknowledge_warning(&self, warning_id: &str) -> Result<()> {
        self.request(
            Method::POST,
            &format!("/api/warnings/{warning_id}/ack"),
        )
        .send()
        .await?
        .error_for_status()?;
        Ok(())
    }

    /// 发布任意领域事件。
    pub async fn publish_event(&self, event: DomainEvent) -> Result<()> {
        self.request(Method::POST, "/api/events")
            .json(&event)
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    /// 保存白板：将 `doc_id` 与其内容字节（WhiteboardSnapshot JSON 正文）封装为
    /// WhiteboardSaved 事件发布，正文由 hub-core 落库到 whiteboards 表。
    /// author 用登录用户 id（而非 token），避免把敏感凭据写入事件。
    pub async fn save_whiteboard(&self, doc_id: &str, content: &[u8]) -> Result<()> {
        let content = String::from_utf8_lossy(content).into_owned();
        self.publish_event(DomainEvent::WhiteboardSaved {
            doc_id: DocId(doc_id.to_string()),
            author: UserId(self.current_user_id()),
            content,
        })
        .await
    }

    /// 提交一条批改成绩（按满分 100 处理），发布 AssignmentGraded 事件。
    /// `assignment_id` 传入真实作业标识，后续成绩下滑预警能点名是哪次作业。
    /// `work_type` 传入该次作业/考核的类型（"homework"/"regular"/"quiz"/"mock"/"final"/"competition"）。
    pub async fn submit_grade(
        &self,
        student_id: &str,
        assignment_id: &str,
        score: f32,
        subject: Subject,
        work_type: &str,
    ) -> Result<()> {
        if !(0.0..=100.0).contains(&score) {
            return Err(anyhow!("score 必须在 0~100 之间，实际为 {score}"));
        }
        self.publish_event(DomainEvent::AssignmentGraded {
            student_id: StudentId(student_id.to_string()),
            assignment_id: assignment_id.to_string(),
            score,
            subject,
            max_score: 100.0,
            graded_at: None,
            work_type: Some(work_type.to_string()),
        })
        .await
    }

    /// 记录一次作业缺交，发布 AssignmentMissing 事件。
    /// `assignment_id` 传入真实作业标识，缺交笔记里会带上它。
    /// `work_type` 传入该次作业/考核的类型（"homework"/"regular"/"quiz"/"mock"/"final"/"competition"）。
    pub async fn record_missing(
        &self,
        student_id: &str,
        assignment_id: &str,
        subject: Subject,
        work_type: &str,
    ) -> Result<()> {
        self.publish_event(DomainEvent::AssignmentMissing {
            student_id: StudentId(student_id.to_string()),
            assignment_id: assignment_id.to_string(),
            subject,
            work_type: Some(work_type.to_string()),
        })
        .await
    }

    /// 获取全部预警规则。
    pub async fn get_rules(&self) -> Result<Vec<WarningRule>> {
        let resp = self
            .request(Method::GET, "/api/rules")
            .send()
            .await?
            .error_for_status()?;
        Ok(resp.json().await?)
    }

    /// 新增一条预警规则。
    pub async fn add_rule(&self, rule: WarningRule) -> Result<()> {
        self.request(Method::POST, "/api/rules")
            .json(&rule)
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    // ─────────────────── C/S 写路径：服务端权威库 ───────────────────

    /// 批量保存成绩（dirty 矩阵落库）。返回服务端归并后的格子数。
    pub async fn save_submissions(
        &self,
        class_id: i32,
        deltas: &[SubmissionDeltaWire],
    ) -> Result<usize> {
        let resp = self
            .request(Method::POST, &format!("/api/classes/{class_id}/submissions"))
            .json(deltas)
            .send()
            .await?
            .error_for_status()?;
        let body: serde_json::Value = resp.json().await?;
        Ok(body["saved"].as_u64().unwrap_or(0) as usize)
    }

    /// 读服务端权威预警（C/S 模式预警页数据源）。
    pub async fn class_warnings(&self, class_id: i32) -> Result<Vec<WarningWire>> {
        let resp = self
            .request(Method::GET, &format!("/api/classes/{class_id}/warnings"))
            .send()
            .await?
            .error_for_status()?;
        Ok(resp.json().await?)
    }

    /// 导入名单（xlsx 字节流），返回 added/updated/failed 报告。
    pub async fn import_students(
        &self,
        class_id: i32,
        xlsx: &[u8],
    ) -> Result<ImportReportWire> {
        let resp = self
            .request(
                Method::POST,
                &format!("/api/classes/{class_id}/students/import"),
            )
            .header("content-type", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet")
            .body(xlsx.to_vec())
            .send()
            .await?
            .error_for_status()?;
        Ok(resp.json().await?)
    }
}

/// 成绩格子的单次修改（与桌面端 `SubmissionDeltaDto` / 服务端 `SubmissionDeltaWire` 对齐）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmissionDeltaWire {
    pub student_id: i32,
    pub assignment_id: i32,
    pub field: String,
    pub value: Option<String>,
}

/// 一条服务端预警（与桌面端 `WarningDto` / 服务端 `WarningWire` 对齐）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WarningWire {
    pub student_id: i32,
    pub warning_id: String,
    pub reason: String,
    pub severity: String,
    pub status: String,
    pub created_at: String,
}

/// 名单导入报告（与服务端 `ImportReportWire` 对齐）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportReportWire {
    pub added: usize,
    pub updated: usize,
    pub failed: usize,
    pub failed_rows: Vec<(String, String)>,
}