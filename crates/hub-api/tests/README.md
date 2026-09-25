# hub-api 集成测试：注入攻击 + 日志注入 + 健壮性/DoS

本目录覆盖 HTTP 层安全测试（不监听端口，全部经 `tower::ServiceExt::oneshot` 派发）。

| 文件 | 主题 | 说明 |
|---|---|---|
| `functional.rs` | 功能基线 | 登录/画像/笔记/事件/预警/规则 CRUD 等的正常与越权路径 |
| `auth_attack.rs` | 认证攻击 | JWT 伪造/过期/被删用户吊销、越权访问 |
| `injection_attack.rs` | 注入攻击 + 日志注入 | 见下表 |
| `robustness.rs` | 健壮性 / DoS | 见下表 |

## A. 注入攻击（`injection_attack.rs`）

对所有用户输入点（`student_id`、`username`、`notes.content`、`subject`、`?status=`、`class`、规则名）注入 SQLi / UNION / 路径穿越 / NoSQL / 控制字符 / 超长 payload，逐点断言 **4xx 拒绝、绝不 500、注入后库表完整、无数据泄露**。

SQL 安全性结论（已核对 `store.rs`）：全部 DB 访问走 `sqlx::query(...)` + `?` 参数化绑定；
唯一 `ORDER BY created_at DESC` 与唯一 `json_extract('$.class_id')` 路径均为固定字面量，**结构上不可注入**。
本目录仍对每个点做黑盒回归（不 500 + 数据完整），作为参数化改动的回归护栏。

| 测试 | 输入点 | 期望 |
|---|---|---|
| `test_attack_student_id_path_batch_safe` | `student_id`（GET profile / POST notes / POST events） | 非 500；sentinel 学生在；无额外预警 |
| `test_attack_login_username_batch_safe` | `username`（登录体） | 注入用户名 401；真实用户仍可登录（users 表完整） |
| `test_attack_notes_content_batch_safe` | `notes.content` | 非 500；含控制字符的 content 原样落库 |
| `test_attack_subject_and_rule_name_batch_safe` | `subject`、规则名 | 非法值安全默认处理，非 500 |
| `test_attack_warnings_status_query_safe` | `?status=` | 解析失败被忽略，非 500、数组结构不变 |
| `test_attack_class_injection_no_privilege_escalation` | `class_id` | 恶意班级号无法越权（403） |
| `test_attack_oversized_content_not_crash` | 1MB content | 非 500、完整落库、档案仍在 |

## B. 日志注入（`injection_attack.rs`）

| 测试 | 手段 | 断言 |
|---|---|---|
| `test_log_injection_login_failure_no_forged_line` | 用户名塞 `\n`+伪造 JSON 行+ANSI ESC | 每行仍合法 JSON、无伪造行、无裸 ESC 字节 |
| `test_log_injection_note_content_no_escape` | content 塞 `\n`+伪造行+ESC | content 原样落库；日志无伪造对象、无裸 ESC |

## C. 健壮性 / DoS（`robustness.rs`）

| 测试 | 场景 | 结果 |
|---|---|---|
| `test_robust_whiteboard_10mb_rejected_not_crash` | 10MB 白板内容（路由 `DefaultBodyLimit=5MB`） | ✅ **413 拒绝**，服务不 OOM、保持健康 |
| `test_robust_1000_concurrent_requests_all_return` | 1000 并发读请求 | ✅ 全部返回、不 panic、全 200；DB 仍可写 |
| `test_robust_empty_body_bad_request` | 空 body（json content-type） | ✅ 400（axum `JsonSyntaxError`） |
| `test_robust_malformed_json_bad_request` | 截断 JSON `{"username":` | ✅ login=400；events=422（`JsonDataError`，安全 4xx，绝不 500） |
| `test_robust_valid_json_missing_fields_unprocessable` | 合法 JSON 缺必填字段 | ✅ 422（`JsonDataError`） |
| `test_robust_login_bruteforce_rate_limited` | 连续 20 次错误密码 | ✅ **429 限流**（`LoginLimiter`：60s 内 5 次失败即封，封禁期内正确密码也无法立刻解除） |

## 待修清单

- ✅ **登录限流已修复**（原 `#[ignore]` 已解除）：`rate_limit.rs::LoginLimiter` 按 IP+用户名
  滑动窗口计数，`handlers.rs::login` 在超阈值后直接返回 `429`，并在封禁期内记录 `login_rate_limited` 审计。