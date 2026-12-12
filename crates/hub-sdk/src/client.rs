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
    /// 业务库主键（PG = users.id）。与上面的 `user_id`（sub，字符串）不是一回事：
    /// 这个是数值主键，桌面端当 UserDto.id 用。
    pg_user_id: Arc<Mutex<Option<i32>>>,
    client: Client,
}

impl HubClient {
    /// 创建客户端，传入服务基地址与初始 token（可随后用 login 更新）。
    pub fn new(base_url: &str, token: &str) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            token: Arc::new(Mutex::new(token.to_string())),
            user_id: Arc::new(Mutex::new(String::new())),
            pg_user_id: Arc::new(Mutex::new(None)),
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
        // 阶段 D 契约：userId（PG users.id）是桌面端唯一的 UserDto.id 来源。
        // 注意这里**不**因为缺失而报错——中枢库模式（未配 HUB_PG_URL）的用户主键是
        // String，没有 i32 主键，userId 合法地为 null。是否必需由消费方判定：
        // 桌面端 CP 模式会显式检查并报错（teacher_id=0 会让归属校验全线失准）。
        *self.pg_user_id.lock().unwrap() = body["userId"].as_i64().map(|v| v as i32);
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
        // 同 login：中枢库模式无 i32 主键，userId 合法为 null，由消费方判定是否必需。
        *self.pg_user_id.lock().unwrap() = body["userId"].as_i64().map(|v| v as i32);
        Ok(token)
    }

    /// 业务库主键（PG = users.id；中枢库模式为 None）。
    /// 桌面端 CP 登录用它当 UserDto.id——阶段 D 删除本地影子账号后的唯一来源。
    pub fn current_pg_user_id(&self) -> Option<i32> {
        *self.pg_user_id.lock().unwrap()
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

    // ── 阶段 B：班级/学生/作业/提交 CRUD + 预警确认（桌面 CP 模式数据源）──

    pub async fn list_classes(&self) -> Result<Vec<ClassWire>> {
        Ok(self.request(Method::GET, "/api/classes").send().await?.error_for_status()?.json().await?)
    }

    pub async fn create_class(&self, name: &str) -> Result<ClassWire> {
        Ok(self
            .request(Method::POST, "/api/classes")
            .json(&serde_json::json!({ "name": name }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    pub async fn delete_class(&self, class_id: i32) -> Result<()> {
        self.request(Method::DELETE, &format!("/api/classes/{class_id}"))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    pub async fn list_students(&self, class_id: i32) -> Result<Vec<StudentWire>> {
        Ok(self
            .request(Method::GET, &format!("/api/classes/{class_id}/students"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    pub async fn list_assignments(&self, class_id: i32) -> Result<Vec<AssignmentWire>> {
        Ok(self
            .request(Method::GET, &format!("/api/classes/{class_id}/assignments"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    pub async fn create_assignment(
        &self,
        class_id: i32,
        date: &str,
        content: &str,
        exam_type: &str,
        subject: Option<&str>,
    ) -> Result<AssignmentWire> {
        Ok(self
            .request(Method::POST, &format!("/api/classes/{class_id}/assignments"))
            .json(&serde_json::json!({
                "date": date,
                "content": content,
                "examType": exam_type,
                "subject": subject,
            }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    pub async fn get_submissions(&self, class_id: i32) -> Result<Vec<SubmissionWire>> {
        Ok(self
            .request(Method::GET, &format!("/api/classes/{class_id}/submissions"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    pub async fn ack_warning(&self, warning_id: &str) -> Result<()> {
        self.request(Method::POST, "/api/warning-ack")
            .json(&serde_json::json!({ "warningId": warning_id }))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    // ── 阶段 C1：知识点树 + 教师评语 ──

    pub async fn list_knowledge_points(&self, subject: &str) -> Result<Vec<KnowledgePointWire>> {
        Ok(self
            .request(Method::GET, &format!("/api/knowledge-points/{subject}"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    pub async fn create_knowledge_point(
        &self,
        subject: &str,
        parent_id: Option<i32>,
        name: &str,
    ) -> Result<i32> {
        Ok(self
            .request(Method::POST, "/api/knowledge-points")
            .json(&serde_json::json!({
                "subject": subject,
                "parentId": parent_id,
                "name": name,
            }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    pub async fn delete_knowledge_point(&self, kp_id: i32) -> Result<i32> {
        Ok(self
            .request(Method::DELETE, &format!("/api/knowledge-points/{kp_id}"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    /// 某班某学期全班评语（导出 PDF 用，一次取回避免 N+1）。
    pub async fn list_class_comments(&self, class_id: i32) -> Result<Vec<TeacherCommentWire>> {
        Ok(self
            .request(Method::GET, &format!("/api/classes/{class_id}/comments"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    pub async fn get_teacher_comment(
        &self,
        class_id: i32,
        student_id: i32,
    ) -> Result<Option<TeacherCommentWire>> {
        Ok(self
            .request(
                Method::GET,
                &format!("/api/classes/{class_id}/comments/{student_id}"),
            )
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    pub async fn save_teacher_comment(
        &self,
        class_id: i32,
        student_id: i32,
        text: &str,
    ) -> Result<()> {
        self.request(
            Method::POST,
            &format!("/api/classes/{class_id}/comments/{student_id}"),
        )
        .json(&serde_json::json!({ "studentId": student_id, "text": text }))
        .send()
        .await?
        .error_for_status()?;
        Ok(())
    }

    // ── 阶段 C2：错题库/掌握度/复习队列/热力图 ──

    /// 录入一条错题（服务端事务：错题 + BKT + 复习入队），返回完整错题行。
    pub async fn add_wrong_question(
        &self,
        student_id: i32,
        assignment_id: i32,
        kp_id: i32,
        error_cause: &str,
        score_lost: f64,
        question_hash: Option<&str>,
    ) -> Result<WrongQuestionWire> {
        Ok(self
            .request(Method::POST, "/api/wrong-questions")
            .json(&serde_json::json!({
                "studentId": student_id,
                "assignmentId": assignment_id,
                "kpId": kp_id,
                "errorCause": error_cause,
                "scoreLost": score_lost,
                "questionHash": question_hash,
            }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    /// 某生某科目掌握度（服务端聚合，与本地同一份纯函数）。
    pub async fn get_student_mastery(
        &self,
        student_id: i32,
        subject: &str,
    ) -> Result<Vec<MasteryViewWire>> {
        Ok(self
            .request(Method::GET, &format!("/api/students/{student_id}/mastery?subject={subject}"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    /// 复习队列（`day` 缺省 = 服务器今天，可传 `YYYY-MM-DD` 预览其它天）。
    pub async fn get_review_queue(&self, class_id: i32, day: Option<&str>) -> Result<Vec<ReviewItemWire>> {
        let mut path = format!("/api/classes/{class_id}/review-queue");
        if let Some(d) = day {
            path = format!("{path}?day={d}");
        }
        Ok(self
            .request(Method::GET, &path)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    /// 重做一条复习题，返回服务端算好的 SM-2/BKT 更新结果。
    pub async fn record_redo(&self, review_id: i32, passed: bool) -> Result<RedoResultWire> {
        Ok(self
            .request(Method::POST, &format!("/api/reviews/{review_id}/redo"))
            .json(&serde_json::json!({ "passed": passed }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    /// 班级热力图。
    pub async fn get_class_heatmap(
        &self,
        class_id: i32,
        subject: &str,
    ) -> Result<HeatmapWire> {
        Ok(self
            .request(
                Method::GET,
                &format!("/api/classes/{class_id}/heatmap?subject={subject}"),
            )
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    /// 订正追踪汇总（某班每次作业的订正进度）。
    pub async fn correction_summary(&self, class_id: i32) -> Result<Vec<CorrectionRowWire>> {
        Ok(self
            .request(Method::GET, &format!("/api/classes/{class_id}/correction-summary"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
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

// ── 阶段 B：与桌面 DTO 字段一一对应的 Wire 结构 ──

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClassWire {
    pub id: i32,
    pub name: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StudentWire {
    pub id: i32,
    pub class_id: i32,
    pub name: String,
    pub student_number: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AssignmentWire {
    pub id: i32,
    pub date: String,
    pub title: String,
    pub subject: String,
    pub exam_type: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubmissionWire {
    pub assignment_id: i32,
    pub student_id: i32,
    pub status: String,
    pub score: Option<String>,
    pub correction_status: String,
    pub wrong_questions: Option<String>,
    pub grade_level: Option<String>,
}

// ── 阶段 C1 Wire DTO ──

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgePointWire {
    pub id: i32,
    pub subject: String,
    pub parent_id: Option<i32>,
    pub name: String,
    pub depth: i32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TeacherCommentWire {
    pub student_id: i32,
    pub semester: String,
    pub text: String,
    pub updated_at: String,
}

// ── 阶段 C2 Wire DTO ──

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WrongQuestionWire {
    pub id: i32,
    pub student_id: i32,
    pub assignment_id: i32,
    pub kp_id: i32,
    pub question_hash: String,
    pub error_cause: String,
    pub score_lost: f64,
    pub is_redo_passed: Option<bool>,
    pub created_at: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MasteryViewWire {
    pub kp_id: i32,
    pub kp_name: String,
    pub parent_id: Option<i32>,
    pub p_mastery: f64,
    pub attempts: i32,
    pub level: String,
    pub is_systemic: bool,
    pub depth: i32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReviewItemWire {
    pub review_id: i32,
    pub student_id: i32,
    pub student_name: String,
    pub kp_id: i32,
    pub kp_name: String,
    pub error_cause: String,
    pub question_hash: String,
    pub due_at: String,
    pub interval_days: i32,
    pub streak: i32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RedoResultWire {
    pub review_id: i32,
    pub passed: bool,
    pub p_mastery: f64,
    pub level: String,
    pub interval_days: i32,
    pub ease: f64,
    pub due_at: String,
    pub graduated: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HeatmapWire {
    pub subject: String,
    pub kp_ids: Vec<i32>,
    pub kp_names: Vec<String>,
    pub rows: Vec<HeatmapRowWire>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HeatmapRowWire {
    pub student_id: i32,
    pub name: String,
    pub student_number: String,
    pub cells: Vec<HeatmapCellWire>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HeatmapCellWire {
    pub p_mastery: Option<f64>,
    pub attempts: i32,
    pub causes: Option<CauseCountsWire>,
    pub is_systemic: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CauseCountsWire {
    pub concept: i64,
    pub compute: i64,
    pub read: i64,
    pub careless: i64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionRowWire {
    pub assignment_id: i32,
    pub date: String,
    pub title: String,
    pub total: i64,
    pub pending: i64,
    pub done: i64,
    pub re_correct: i64,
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