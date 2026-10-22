//! # G7：SQLite 本地存档 + 多考次成长曲线（设计方案 §四 / §三）
//!
//! 表结构按方案 §四 的数据模型（六表），存储引擎用 **sqlx**——
//! 方案原文写 rusqlite，但本仓有 libsqlite3-sys 版本互斥红线（桌面端 sqlx 0.26 系），
//! **禁 rusqlite**，sqlx 与桌面同源零冲突。库文件路径由调用方给（CLI `--db`），
//! 不写 `%APPDATA%`（设计方案 §七：不留成绩明文）。
//!
//! - `save_exam`：按 `exam.name` 幂等——同名重导 = 删旧插新（一个事务，可复现导入）；
//! - `growth_curve`：某学生的跨考次 total / T 分数 / PR（按考试日期排序）——
//!   **T 分数画成长曲线是家长会和教学反思里最有说服力的一张图**。

use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqliteRow};
use sqlx::Row;

use crate::import::ExamData;
use crate::report::AnalysisReport;
use crate::{GaError, GaResult};

/// 打开（必要时创建）本地分析库。
pub async fn open_db(path: &str) -> GaResult<SqlitePool> {
    let opts = SqliteConnectOptions::from_str(&format!("sqlite://{path}"))
        .map_err(|e| GaError::Io(e.to_string()))?
        .create_if_missing(true);
    let pool = SqlitePool::connect_with(opts)
        .await
        .map_err(|e| GaError::Io(format!("打不开分析库 {path}：{e}")))?;
    init_db(&pool).await?;
    Ok(pool)
}

/// 内存库（测试 / 一次性分析）。
pub async fn open_db_memory() -> GaResult<SqlitePool> {
    let pool = SqlitePool::connect("sqlite::memory:")
        .await
        .map_err(|e| GaError::Io(e.to_string()))?;
    init_db(&pool).await?;
    Ok(pool)
}

/// 建表（方案 §四 的六表；`knowledge_id` 预留给题库闭环，暂存 NULL）。
pub async fn init_db(pool: &SqlitePool) -> GaResult<()> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS exam (
          id INTEGER PRIMARY KEY,
          name TEXT NOT NULL UNIQUE,
          subject TEXT NOT NULL DEFAULT '',
          grade TEXT NOT NULL DEFAULT '',
          term TEXT NOT NULL DEFAULT '',
          full_score REAL NOT NULL,
          exam_date INTEGER,
          pass_line REAL DEFAULT 60,
          good_line REAL DEFAULT 75,
          excellent_line REAL DEFAULT 85,
          import_spec_json TEXT,
          created_at INTEGER
        );
        CREATE TABLE IF NOT EXISTS student (
          code TEXT PRIMARY KEY, name TEXT, class TEXT
        );
        CREATE TABLE IF NOT EXISTS score (
          exam_id INTEGER, student_code TEXT,
          item_label TEXT,
          raw TEXT,
          is_correct INTEGER,
          score REAL,
          PRIMARY KEY (exam_id, student_code, item_label)
        );
        CREATE TABLE IF NOT EXISTS item_stat (
          exam_id INTEGER, item_label TEXT,
          knowledge_id INTEGER,
          p_value REAL,
          disc_d REAL,
          point_biserial REAL,
          omit_rate REAL,
          option_rate_json TEXT,
          nonfunctioning_json TEXT,
          cp_index REAL,
          n_valid INTEGER,
          reliable INTEGER,
          PRIMARY KEY (exam_id, item_label)
        );
        CREATE TABLE IF NOT EXISTS student_stat (
          exam_id INTEGER, student_code TEXT,
          total REAL, z_score REAL, t_score REAL,
          percentile REAL, stanine INTEGER,
          cs_index REAL, category TEXT,
          PRIMARY KEY (exam_id, student_code)
        );
        CREATE TABLE IF NOT EXISTS exam_stat (
          exam_id INTEGER PRIMARY KEY,
          n INTEGER, mean REAL, median REAL, std_dev REAL, cv REAL,
          skewness REAL, kurtosis REAL,
          cronbach_alpha REAL, kr20 REAL,
          sp_disparity REAL,
          pass_rate REAL, excellent_rate REAL
        );
        "#,
    )
    .execute(pool)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// 把一场考试的完整分析存入库（含 `import_spec_json` 快照，可复现导入）。
///
/// `exam_date`：`YYYY-MM-DD`（成长曲线的横轴）；同名考试重导 = 删旧插新。
/// 返回 exam id。
pub async fn save_exam(
    pool: &SqlitePool,
    report: &AnalysisReport,
    data: &ExamData,
    exam_date: &str,
) -> GaResult<i64> {
    let mut tx = pool.begin().await.map_err(db_err)?;

    // 同名幂等：删旧（子表级联手动删，schema 未开外键）
    let old: Option<i64> = sqlx::query_scalar("SELECT id FROM exam WHERE name = ?")
        .bind(&report.title)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;
    if let Some(id) = old {
        for t in ["score", "item_stat", "student_stat", "exam_stat"] {
            sqlx::query(&format!("DELETE FROM {t} WHERE exam_id = ?"))
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
        }
        sqlx::query("DELETE FROM exam WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }

    let date_epoch = date_to_epoch(exam_date);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let spec_json = data.spec.to_json()?;

    let exam_id: i64 = sqlx::query(
        "INSERT INTO exam (name, subject, grade, term, full_score, exam_date,
           pass_line, good_line, excellent_line, import_spec_json, created_at)
         VALUES (?, '', '', '', ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&report.title)
    .bind(report.full_score)
    .bind(date_epoch)
    .bind(report.thresholds.pass)
    .bind(report.thresholds.good)
    .bind(report.thresholds.excellent)
    .bind(&spec_json)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?
    .last_insert_rowid();

    // student + score + student_stat
    for s in &data.students {
        sqlx::query("INSERT OR REPLACE INTO student (code, name, class) VALUES (?, ?, ?)")
            .bind(&s.code)
            .bind(&s.name)
            .bind(&s.class)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }
    let stat_by_code: std::collections::BTreeMap<&str, &crate::report::StudentReport> =
        report.students.iter().map(|x| (x.code.as_str(), x)).collect();
    for (meta, col) in data.items.iter().zip(0..data.items.len()) {
        let _ = meta;
        for s in &data.students {
            let a = &s.answers[col];
            sqlx::query(
                "INSERT OR REPLACE INTO score (exam_id, student_code, item_label, raw, is_correct, score)
                 VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(exam_id)
            .bind(&s.code)
            .bind(&meta.label)
            .bind(&a.raw)
            .bind(a.is_correct.map(|b| b as i64))
            .bind(a.score)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }
    }
    for s in &data.students {
        if let Some(st) = stat_by_code.get(s.code.as_str()) {
            sqlx::query(
                "INSERT OR REPLACE INTO student_stat
                   (exam_id, student_code, total, z_score, t_score, percentile, stanine, cs_index, category)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(exam_id)
            .bind(&s.code)
            .bind(st.total)
            .bind(st.scores.z)
            .bind(st.scores.t)
            .bind(st.scores.percentile)
            .bind(st.scores.stanine as i64)
            .bind(st.sp_caution)
            .bind(&st.sp_zone)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        } else {
            // 缺考生：只记原始总分 0 与缺考标记（无导出分数）
            sqlx::query(
                "INSERT OR REPLACE INTO student_stat
                   (exam_id, student_code, total, z_score, t_score, percentile, stanine, cs_index, category)
                 VALUES (?, ?, 0, NULL, NULL, NULL, NULL, NULL, '缺考')",
            )
            .bind(exam_id)
            .bind(&s.code)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }
    }

    // item_stat（option_rate / nonfunctioning 来自干扰项分析；cp 来自 S-P 题注意系数）
    let cp_by_label: std::collections::BTreeMap<&str, f32> = report
        .sp
        .item_labels
        .iter()
        .zip(report.sp.item_caution.iter())
        .map(|(l, c)| (l.as_str(), *c))
        .collect();
    for it in &report.items {
        let distractor = report.distractors.iter().find(|r| r.label == it.label);
        let option_rate = distractor.map(|r| {
            serde_json::to_string(&r.options.iter().map(|o| (&o.option, o.rate)).collect::<Vec<_>>())
                .unwrap_or_else(|_| "[]".into())
        });
        let nonf = distractor.map(|r| {
            serde_json::to_string(
                &r.options
                    .iter()
                    .filter(|o| o.non_functioning)
                    .map(|o| &o.option)
                    .collect::<Vec<_>>(),
            )
            .unwrap_or_else(|_| "[]".into())
        });
        sqlx::query(
            "INSERT OR REPLACE INTO item_stat
               (exam_id, item_label, knowledge_id, p_value, disc_d, point_biserial,
                omit_rate, option_rate_json, nonfunctioning_json, cp_index, n_valid, reliable)
             VALUES (?, ?, NULL, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(exam_id)
        .bind(&it.label)
        .bind(it.p_value)
        .bind(it.disc_d)
        .bind(it.point_biserial)
        .bind(it.omit_rate)
        .bind(option_rate)
        .bind(nonf)
        .bind(cp_by_label.get(it.label.as_str()).copied())
        .bind(it.n_valid as i64)
        .bind(it.reliable as i64)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    }

    // exam_stat
    let d = &report.descriptive;
    sqlx::query(
        "INSERT OR REPLACE INTO exam_stat
           (exam_id, n, mean, median, std_dev, cv, skewness, kurtosis,
            cronbach_alpha, kr20, sp_disparity, pass_rate, excellent_rate)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(exam_id)
    .bind(d.n as i64)
    .bind(d.mean)
    .bind(d.median)
    .bind(d.std_dev)
    .bind(d.cv)
    .bind(d.skewness)
    .bind(d.kurtosis)
    .bind(report.reliability.cronbach_alpha)
    .bind(report.reliability.kr20)
    .bind(report.sp.disparity)
    .bind(d.pass_rate)
    .bind(d.excellent_rate)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;

    tx.commit().await.map_err(db_err)?;
    Ok(exam_id)
}

/// 成长曲线的一个点。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrowthPoint {
    pub exam_name: String,
    /// `YYYY-MM-DD`。
    pub date: String,
    pub total: f32,
    pub t_score: Option<f32>,
    pub percentile: Option<f32>,
}

/// 某学生的跨考次成长数据（按考试日期升序；同日按 exam_id）。
pub async fn growth_curve(pool: &SqlitePool, code: &str) -> GaResult<Vec<GrowthPoint>> {
    let rows: Vec<SqliteRow> = sqlx::query(
        "SELECT e.name, e.exam_date, ss.total, ss.t_score, ss.percentile
         FROM student_stat ss JOIN exam e ON e.id = ss.exam_id
         WHERE ss.student_code = ?
         ORDER BY e.exam_date, e.id",
    )
    .bind(code)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(|r| GrowthPoint {
            exam_name: r.get::<String, _>("name"),
            date: epoch_to_date(r.get::<Option<i64>, _>("exam_date")),
            total: r.get::<f32, _>("total"),
            t_score: r.get::<Option<f32>, _>("t_score"),
            percentile: r.get::<Option<f32>, _>("percentile"),
        })
        .collect())
}

/// G8 接缝：导出全部考试的项目指标（将来题库 ingest 的载荷）。
///
/// 题库（`本地题库与自动组卷_设计方案.md`）落地后，由它拉取本 JSON 回写
/// `item` 表的 p_value / disc_ctt / point_biserial / quality；届时本函数退役为直连 sync。
pub async fn export_itemstat_json(pool: &SqlitePool) -> GaResult<String> {
    let rows: Vec<SqliteRow> = sqlx::query(
        "SELECT e.name AS exam_name, i.item_label, i.p_value, i.disc_d, i.point_biserial,
                i.omit_rate, i.option_rate_json, i.nonfunctioning_json, i.cp_index,
                i.n_valid, i.reliable
         FROM item_stat i JOIN exam e ON e.id = i.exam_id
         ORDER BY e.exam_date, e.id, i.item_label",
    )
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    let items: Vec<serde_json::Value> = rows
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "exam": r.get::<String, _>("exam_name"),
                "item": r.get::<String, _>("item_label"),
                "p_value": r.get::<Option<f64>, _>("p_value"),
                "disc_d": r.get::<Option<f64>, _>("disc_d"),
                "point_biserial": r.get::<Option<f64>, _>("point_biserial"),
                "omit_rate": r.get::<Option<f64>, _>("omit_rate"),
                "option_rate": r.get::<Option<String>, _>("option_rate_json")
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()),
                "nonfunctioning": r.get::<Option<String>, _>("nonfunctioning_json")
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()),
                "cp_index": r.get::<Option<f64>, _>("cp_index"),
                "n_valid": r.get::<Option<i64>, _>("n_valid"),
                "reliable": r.get::<Option<i64>, _>("reliable").map(|v| v != 0),
            })
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({
        "schema": "drafftink.grade-analyzer.itemstat/1",
        "note": "负区分度题（disc_d<0）在题库侧应置 quality=deprecated",
        "items": items
    }))
    .map_err(|e| GaError::Io(e.to_string()))
}

// ── helpers ──

fn db_err(e: sqlx::Error) -> GaError {
    GaError::Io(format!("数据库操作失败：{e}"))
}

/// 今天的 `YYYY-MM-DD`（UTC；CLI `--date` 缺省值）。
pub fn today_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    epoch_to_date(Some(secs))
}

/// `YYYY-MM-DD` → unix 秒（UTC 零点）；解析失败为 NULL。
fn date_to_epoch(date: &str) -> Option<i64> {
    let parts: Vec<&str> = date.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let (y, m, d) = (
        parts[0].parse::<i64>().ok()?,
        parts[1].parse::<i64>().ok()?,
        parts[2].parse::<i64>().ok()?,
    );
    // civil-date → days 算法（Howard Hinnant 版，纯整数，不引 chrono）
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400)
}

/// unix 秒 → `YYYY-MM-DD`。
fn epoch_to_date(secs: Option<i64>) -> String {
    let Some(secs) = secs else { return "—".into() };
    let days = secs.div_euclid(86400);
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

use std::str::FromStr;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::descriptive::Thresholds;
    use crate::import::{CellAnswer, ExamData, ItemKind, ItemMeta, StudentRow};
    use crate::spec::{ImportSpec, ObjectiveCol};
    use crate::report::AnalysisReport;

    fn fixture() -> ExamData {
        let spec = ImportSpec {
            header_row: 0,
            col_student_id: 0,
            col_name: None,
            col_class: None,
            col_total: None,
            objective: vec![
                ObjectiveCol {
                    col: 0,
                    label: "T1".into(),
                    answer: "A".into(),
                    score: 2.0,
                    options: vec!["A".into(), "B".into()],
                },
                ObjectiveCol {
                    col: 1,
                    label: "T2".into(),
                    answer: "B".into(),
                    score: 2.0,
                    options: vec!["A".into(), "B".into()],
                },
            ],
            subjective: vec![],
            missing_tokens: vec!["缺考".into()],
            full_score: 4.0,
        };
        // (T1,T2)：S-P 表需要 ≥2 题
        let rows = [("s1", "A", "A"), ("s2", "A", "B"), ("s3", "B", "A"), ("s4", "A", "B"), ("s5", "B", "B")];
        ExamData {
            spec,
            items: vec![
                ItemMeta {
                    label: "T1".into(),
                    kind: ItemKind::Objective {
                        answer: "A".into(),
                        score: 2.0,
                        options: vec!["A".into(), "B".into()],
                    },
                },
                ItemMeta {
                    label: "T2".into(),
                    kind: ItemKind::Objective {
                        answer: "B".into(),
                        score: 2.0,
                        options: vec!["A".into(), "B".into()],
                    },
                },
            ],
            students: rows
                .into_iter()
                .map(|(code, a1, a2)| {
                    // T1 对 "A"、T2 对 "B"（与 objective 的 answer 一致）
                    let answers = vec![
                        CellAnswer {
                            raw: a1.into(),
                            score: if a1 == "A" { 2.0 } else { 0.0 },
                            is_correct: Some(a1 == "A"),
                            omitted: false,
                        },
                        CellAnswer {
                            raw: a2.into(),
                            score: if a2 == "B" { 2.0 } else { 0.0 },
                            is_correct: Some(a2 == "B"),
                            omitted: false,
                        },
                    ];
                    StudentRow {
                        code: code.into(),
                        name: String::new(),
                        class: "c".into(),
                        absent: false,
                        answers,
                        sheet_total: None,
                    }
                })
                .collect(),
            issues: vec![],
        }
    }

    #[tokio::test]
    async fn save_query_and_growth_roundtrip() {
        let pool = open_db_memory().await.unwrap();
        let data = fixture();
        let r1 = AnalysisReport::build(&data, "月考一", &Thresholds::default()).unwrap();
        let id = save_exam(&pool, &r1, &data, "2026-09-01").await.unwrap();
        assert!(id > 0);

        // 幂等重导：同名不产生第二条 exam
        let r1b = AnalysisReport::build(&data, "月考一", &Thresholds::default()).unwrap();
        save_exam(&pool, &r1b, &data, "2026-09-01").await.unwrap();
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM exam")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 1);

        // 第二次考试（分数不同）→ 成长曲线两点
        let mut data2 = fixture();
        for s in data2.students.iter_mut() {
            s.answers[0].score = 0.0; // 全体退化，制造不同 T 分
        }
        let r2 = AnalysisReport::build(&data2, "月考二", &Thresholds::default()).unwrap();
        save_exam(&pool, &r2, &data2, "2026-10-01").await.unwrap();

        let curve = growth_curve(&pool, "s1").await.unwrap();
        assert_eq!(curve.len(), 2);
        assert_eq!(curve[0].date, "2026-09-01");
        assert_eq!(curve[1].date, "2026-10-01");
        assert!(curve[0].t_score.unwrap() > curve[1].t_score.unwrap(), "s1 退步 → T 分下降");

        // G8 接缝：itemstat 导出可解析
        let json = export_itemstat_json(&pool).await.unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["schema"], "drafftink.grade-analyzer.itemstat/1");
        assert!(v["items"].as_array().unwrap().len() >= 2);
    }

    #[test]
    fn date_epoch_roundtrip() {
        let e = date_to_epoch("2026-10-21").unwrap();
        assert_eq!(epoch_to_date(Some(e)), "2026-10-21");
        assert_eq!(epoch_to_date(None), "—");
        assert_eq!(date_to_epoch("bad"), None);
    }
}
