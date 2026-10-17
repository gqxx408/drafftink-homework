//! 快照合并：把 driver 读出来的「本机行 + 远端事件」合成判定输入。
//!
//! ## 为什么这段在 domain 而不在 driver
//!
//! 合并规则**是领域规则**，不是 I/O：
//! - 远端事件命中本机归一化键要**去重**（#83，否则同一笔成绩算两遍）；
//! - 远端事件带别的学科名时不能塞进当前科（否则「同事的物理卷拉低了语文趋势」）；
//! - 本机没录学科的桶要**顺带收下**学科名对不上的远端事件
//!   （现实中多数作业没录学科，同事同步来的事件一定带学科名，
//!   不收就等于同事补录的成绩没同步过来）。
//!
//! 任何一条放错 driver，两端就会在同一份 `hw.db` 上算出不同序列——
//! 于是同一个老师在手机和电脑上看到不同的预警。所以它必须在两端共用。

use homework_ports::snapshot::{
    ClassRow, ClassSnapshot, RemoteEventRow, ScoreRecord, StudentRow, StudentSnapshot,
    SubjectSnapshot, SubmissionRow,
};
use std::collections::{BTreeMap, HashSet};

/// 作业归一化键 `{date}|{title}`。
///
/// ⚠️ 必须与 `p2p::sync::assignment_key` **逐字一致**：它是跨机对账的锚点，
/// 两处各写一份格式，重复事件就永远对不上账。
pub fn assignment_key(date: &str, title: &str) -> String {
    format!("{}|{}", date.trim(), title.trim())
}

/// 学科归一键：中文名与英文名并成同一桶，空串 = 老库没录学科。
///
/// 同样必须与 `subject::canon` 逐字一致。
pub fn subject_canon(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return String::new();
    }
    subject_parse(raw).as_str().to_string()
}

/// 中文名/英文名 → `Subject`，认不出（含空）一律 `Other`。
pub fn subject_parse(raw: &str) -> hub_core::Subject {
    let t = raw.trim();
    match t {
        "语文" | "語文" => hub_core::Subject::Chinese,
        "数学" | "數學" => hub_core::Subject::Math,
        "英语" | "英語" => hub_core::Subject::English,
        _ => t.parse().unwrap_or(hub_core::Subject::Other),
    }
}

/// 界面显示名（中文）。
pub fn subject_label(s: hub_core::Subject) -> &'static str {
    match s {
        hub_core::Subject::Chinese => "语文",
        hub_core::Subject::Math => "数学",
        hub_core::Subject::English => "英语",
        hub_core::Subject::Other => "其它",
    }
}

/// 百分制字符串 → 分数。`None` = 没录成绩。
///
/// ⚠️ 必须与 `db::worker::score_to_percent` **逐字一致**：
/// 它决定「这条提交算不算一条有效成绩」。两处各写一份，
/// 同一份 hw.db 在两端就会数出不同的成绩条数。
pub fn score_to_percent(score: Option<&str>) -> Option<f32> {
    let s = score?.trim();
    if s.is_empty() {
        return None;
    }
    // A/B/C/D 等级 → 固定百分制（与既有实现同口径）
    let pct = match s.to_ascii_uppercase().as_str() {
        "A" => Some(90.0),
        "B" => Some(75.0),
        "C" => Some(60.0),
        "D" => Some(40.0),
        _ => None,
    };
    if let Some(p) = pct {
        return Some(p);
    }
    s.parse::<f32>().ok().filter(|v| v.is_finite())
}

/// 跨机同步键：`class_uid` 为空时按 `class_id + name` 兜底。
pub fn class_key_of(class_id: i32, name: &str, class_uid: &str) -> String {
    let uid = class_uid.trim();
    if !uid.is_empty() {
        return uid.to_string();
    }
    // 兜底：班级名里的空白与标点去掉，避免「五(3) 」与「五(3)」算两个班
    let cleaned: String = name
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
        .collect();
    format!("{class_id}-{cleaned}")
}

/// 合并一个学生的「本机 + 远端」观测。
///
/// `subjects` 是本班要算的学科（已按固定序排好）；`labeled` 是其中
/// **标了名**的那些（空桶不在内）——它决定远端事件能否落进「没录学科」桶。
pub fn merge_student(
    stu: &StudentRow,
    local: &[SubmissionRow],
    remote: &[RemoteEventRow],
    subjects: &[String],
    labeled: &HashSet<String>,
    since: &str,
) -> StudentSnapshot {
    let mut local_keys: HashSet<String> = HashSet::new();
    let mut by_subject: BTreeMap<String, Vec<ScoreRecord>> = BTreeMap::new();
    let mut missing: BTreeMap<String, usize> = BTreeMap::new();
    let mut in_window: BTreeMap<String, usize> = BTreeMap::new();

    for k in subjects {
        by_subject.entry(k.clone()).or_default();
    }

    // ── 本机：submissions × assignments ──
    for row in local {
        // 归一化键：只要该生在这份作业上有提交行就登记（#83 跨机对账用）。
        // 与科目无关，全登记——远端任何一科的重复事件都要能对上账。
        local_keys.insert(assignment_key(&row.date, &row.title));

        let key = subject_canon(&row.subject);
        if !by_subject.contains_key(&key) {
            continue;
        }
        if row.status == "未交" {
            if row.date.as_str() >= since {
                *missing.entry(key.clone()).or_default() += 1;
                *in_window.entry(key).or_default() += 1;
            }
            continue;
        }
        let Some(pct) = score_to_percent(row.score.as_deref()) else {
            continue;
        };
        if row.date.as_str() >= since {
            *in_window.entry(key.clone()).or_default() += 1;
        }
        by_subject.entry(key).or_default().push(ScoreRecord {
            student_number: stu.student_number.clone(),
            subject_raw: row.subject.clone(),
            // 本机成绩一律按百分制存（A/B/C 也换算成百分制），满分固定 100。
            raw_score: pct,
            max_score: 100.0,
            work_type: row.exam_type.clone(),
            sequence: 0, // 稍后统一编号
            date: row.date.clone(),
        });
    }

    // ── 远端：同事同步来的投影（发送方已排除自己）──
    for ev in remote {
        let date = ev.occurred_at.get(..10).unwrap_or("").to_string();
        // 跨机作业对账（#83）：命中本机 local_keys 的远端事件视为同一份作业
        // 的重复录入，跳过不双计。
        if local_keys.contains(&ev.assignment_key) {
            continue;
        }
        // 学科归属（对应旧引擎的 `belongs` 判定，逐字等价）：
        //   1) 事件归一键就是某个桶键 → 落进那个桶；
        //   2) 否则，若存在「没录学科」的桶，且事件的学科**没被本机标名**，
        //      落进未分科桶——现实中多数作业没录学科，而同事同步来的事件
        //      一定带学科名，不收就等于同事补录的成绩没同步过来。
        // 唯一不允许的是：把「别的、已标名」学科的成绩塞进某个已标名桶
        // （会算出「同事的物理卷拉低了语文趋势」这种假结论）。
        let canon = subject_canon(&ev.subject);
        let target = if by_subject.contains_key(&canon) {
            canon.clone()
        } else if by_subject.contains_key("") && !labeled.contains(&canon) {
            String::new()
        } else {
            continue;
        };

        match ev.kind.as_str() {
            "missing" => {
                if date.as_str() >= since {
                    *missing.entry(target.clone()).or_default() += 1;
                    *in_window.entry(target).or_default() += 1;
                }
            }
            "grade" => {
                let Some(score) = ev.score else { continue };
                if date.as_str() >= since {
                    *in_window.entry(target.clone()).or_default() += 1;
                }
                by_subject.entry(target).or_default().push(ScoreRecord {
                    student_number: stu.student_number.clone(),
                    subject_raw: ev.subject.clone(),
                    raw_score: score as f32,
                    max_score: ev.max_score.unwrap_or(100.0).max(1.0) as f32,
                    work_type: ev.work_type.clone(),
                    sequence: 0,
                    date,
                });
            }
            _ => {}
        }
    }

    // ── 排序 + 编号（sequence 从 1 起）──
    let buckets: Vec<SubjectSnapshot> = by_subject
        .into_iter()
        .map(|(k, mut recs)| {
            recs.sort_by(|a, b| {
                a.date
                    .cmp(&b.date)
                    // 同一天多份作业用 work_type+subject 稳定排序，避免顺序漂移
                    .then_with(|| a.work_type.cmp(&b.work_type))
                    .then_with(|| a.subject_raw.cmp(&b.subject_raw))
            });
            for (i, r) in recs.iter_mut().enumerate() {
                r.sequence = i + 1;
            }
            let m = missing.get(&k).copied().unwrap_or(0);
            let n = in_window.get(&k).copied().unwrap_or(0);
            SubjectSnapshot {
                subject_key: k,
                records: recs,
                missing_in_window: m,
                assignments_in_window: n,
            }
        })
        .collect();

    // local_keys 排序输出：HashSet 迭代序不确定，不排序会让契约测试
    // 的逐字节比对假阳性。
    let mut local_keys: Vec<String> = local_keys.into_iter().collect();
    local_keys.sort();

    StudentSnapshot {
        student_id: stu.id,
        student_number: stu.student_number.clone(),
        by_subject: buckets,
        local_keys,
    }
}

/// 组装一个班的快照（driver 读完之后调它）。
#[allow(clippy::too_many_arguments)]
pub fn build_snapshot(
    class: ClassRow,
    class_key: String,
    subject_filter: Option<&str>,
    subject_raws: &[String],
    roster: &[StudentRow],
    per_student: &[(Vec<SubmissionRow>, Vec<RemoteEventRow>)],
    since: &str,
) -> ClassSnapshot {
    // 要算哪些科：固定序（语文→数学→英语→其它，空桶最后）。
    // 顺序固定是重算结果稳定的前提。
    let subjects: Vec<String> = match subject_filter {
        Some(s) => vec![subject_canon(s)],
        None => {
            let mut out: Vec<String> = Vec::new();
            for raw in subject_raws {
                let k = subject_canon(raw);
                if !out.contains(&k) {
                    out.push(k);
                }
            }
            out.sort_by_key(|k| (subject_parse(k) as u8, k.is_empty()));
            out
        }
    };
    let labeled: HashSet<String> =
        subjects.iter().filter(|k| !k.is_empty()).cloned().collect();

    let mut students = Vec::with_capacity(roster.len());
    for (stu, (local, remote)) in roster.iter().zip(per_student) {
        students.push(merge_student(stu, local, remote, &subjects, &labeled, since));
    }

    ClassSnapshot {
        class,
        class_key,
        subjects,
        students,
        since: since.to_string(),
    }
}


/// 通用读快照：任何 [`SnapshotRepository`] 实现都能用。
///
/// **为什么放这里而不是 driver**：读快照是「I/O + 领域合并」的接缝，
/// 桌面（sqlx）与移动（rusqlite）必须走**同一段**合并逻辑，
/// 否则同一份 hw.db 在两端会算出不同序列。
///
/// 桌面侧 `homework_core::hub::sqlx_repo::build_class_snapshot` 是它的
/// 同构实现（那边因为已有大量调用点而保留），两者由
/// `crates/homework-core/tests/cross_driver_parity.rs` 的黄金文件比对锁定。
pub async fn build_snapshot_via(
    repo: &dyn homework_ports::snapshot::SnapshotRepository,
    class_id: i32,
    subject_filter: Option<&str>,
    since: &str,
    peer_id: &str,
) -> Result<ClassSnapshot, homework_ports::CoreError> {
    use homework_ports::snapshot::{RemoteEventRow, StudentRow, SubmissionRow};

    let Some(class) = repo.class(class_id).await? else {
        // 班级不存在 → 空快照（判定层自然产出空决策，不写库）
        return Ok(build_snapshot(
            ClassRow { id: class_id, name: String::new(), class_uid: String::new() },
            String::new(),
            subject_filter,
            &[],
            &[],
            &[],
            since,
        ));
    };
    let class_key = class_key_of(class.id, &class.name, &class.class_uid);
    let subject_raws = repo.subject_raws(class_id).await?;
    let roster: Vec<StudentRow> = repo.students(class_id).await?;

    let mut per_student: Vec<(Vec<SubmissionRow>, Vec<RemoteEventRow>)> =
        Vec::with_capacity(roster.len());
    for stu in &roster {
        let local = repo.local_submissions(class_id, stu.id).await?;
        let remote = repo.remote_events(&class_key, &stu.student_number, peer_id).await?;
        per_student.push((local, remote));
    }

    Ok(build_snapshot(class, class_key, subject_filter, &subject_raws, &roster, &per_student, since))
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_to_percent_matches_legacy_mapping() {
        // A/B/C/D 映射与 db::worker::score_to_percent 逐字一致。
        // 改这里必须同步改那边，否则同一份 hw.db 两端数出的成绩条数不同。
        assert_eq!(score_to_percent(Some("85")), Some(85.0));
        assert_eq!(score_to_percent(Some("A")), Some(90.0));
        assert_eq!(score_to_percent(Some("b")), Some(75.0));
        assert_eq!(score_to_percent(Some("C")), Some(60.0));
        assert_eq!(score_to_percent(Some("D")), Some(40.0));
        assert_eq!(score_to_percent(None), None);
        assert_eq!(score_to_percent(Some("  ")), None);
        assert_eq!(score_to_percent(Some("abc")), None, "非数字应返回 None");
        assert_eq!(score_to_percent(Some("NaN")), None, "NaN 必须被拒");
    }

    #[test]
    fn subject_canon_merges_chinese_and_english() {
        // 中英两种写法必须并进同一桶，否则一科被拆两半各算一遍
        assert_eq!(subject_canon("语文"), "Chinese");
        assert_eq!(subject_canon("Chinese"), "Chinese");
        assert_eq!(subject_canon("chinese"), "Chinese");
        assert_eq!(subject_canon("数学"), "Math");
        assert_eq!(subject_canon("英语"), "English");
        // 空串 = 老库没录学科，是合法且必须保留的桶
        assert_eq!(subject_canon(""), "");
        assert_eq!(subject_canon("   "), "");
        // 小四门走 Other（中性容差）
        assert_eq!(subject_canon("物理"), "Other");
    }

    #[test]
    fn assignment_key_normalizes_whitespace() {
        // 跨机对账的锚点：两端必须算出同一个键
        assert_eq!(assignment_key("2026-10-01", "练习"), "2026-10-01|练习");
        assert_eq!(assignment_key(" 2026-10-01 ", " 练习 "), "2026-10-01|练习");
    }

    #[test]
    fn class_key_falls_back_when_uid_missing() {
        assert_eq!(class_key_of(1, "五(3)", "abc"), "abc");
        // uid 为空 → 用 id + 清洗后的班级名
        assert_eq!(class_key_of(1, "五(3)", ""), "1-五(3)");
        // 空白差异不该造出两个班
        assert_eq!(class_key_of(1, "五(3) ", ""), class_key_of(1, "五(3)", ""));
    }

    #[test]
    fn local_rows_are_bucketed_by_their_own_subject() {
        // 回归测试（对应 2026-10-03 修的 #82 漏网 bug）：
        // 张三的语文成绩绝不能跑进英语桶。
        let stu = StudentRow {
            id: 1,
            class_id: 1,
            student_number: "0001".into(),
            name: "张三".into(),
        };
        let local = vec![
            SubmissionRow {
                date: "2026-09-25".into(),
                title: "语文一".into(),
                exam_type: "regular".into(),
                subject: "语文".into(),
                status: "已交".into(),
                score: Some("85".into()),
            },
            SubmissionRow {
                date: "2026-09-30".into(),
                title: "语文二".into(),
                exam_type: "regular".into(),
                subject: "语文".into(),
                status: "已交".into(),
                score: Some("70".into()),
            },
        ];
        let subjects = vec!["Chinese".to_string(), "Math".to_string()];
        let labeled: HashSet<String> = subjects.iter().cloned().collect();
        let snap = merge_student(&stu, &local, &[], &subjects, &labeled, "2026-09-19");

        let chinese = snap.by_subject.iter().find(|b| b.subject_key == "Chinese").unwrap();
        let math = snap.by_subject.iter().find(|b| b.subject_key == "Math").unwrap();
        assert_eq!(chinese.records.len(), 2, "语文桶应有 2 条");
        assert_eq!(math.records.len(), 0, "数学桶不该有语文的成绩");
        // sequence 按日期升序编号
        assert_eq!(chinese.records[0].sequence, 1);
        assert_eq!(chinese.records[1].sequence, 2);
        assert_eq!(chinese.records[0].date, "2026-09-25");
    }

    #[test]
    fn missing_counts_land_in_the_right_subject_bucket() {
        let stu = StudentRow { id: 3, class_id: 1, student_number: "0003".into(), name: "王五".into() };
        let local = vec![SubmissionRow {
            date: "2026-09-26".into(),
            title: "英语一".into(),
            exam_type: "regular".into(),
            subject: "英语".into(),
            status: "未交".into(),
            score: None,
        }];
        let subjects = vec!["Chinese".to_string(), "English".to_string()];
        let labeled: HashSet<String> = subjects.iter().cloned().collect();
        let snap = merge_student(&stu, &local, &[], &subjects, &labeled, "2026-09-19");

        let en = snap.by_subject.iter().find(|b| b.subject_key == "English").unwrap();
        let zh = snap.by_subject.iter().find(|b| b.subject_key == "Chinese").unwrap();
        assert_eq!(en.missing_in_window, 1, "英语桶应记 1 次缺交");
        assert_eq!(zh.missing_in_window, 0, "语文桶不该被扣缺交");
    }

    #[test]
    fn remote_dedup_by_assignment_key() {
        // #83：键相同的远端事件视为同一份作业，不双计
        let stu = StudentRow { id: 1, class_id: 1, student_number: "0001".into(), name: "张三".into() };
        let local = vec![SubmissionRow {
            date: "2026-10-01".into(),
            title: "课时练习1".into(),
            exam_type: "regular".into(),
            subject: "语文".into(),
            status: "已交".into(),
            score: Some("85".into()),
        }];
        let remote = vec![
            // 同键 → 应被跳过
            RemoteEventRow {
                assignment_key: assignment_key("2026-10-01", "课时练习1"),
                subject: "语文".into(),
                kind: "grade".into(),
                score: Some(80.0),
                max_score: Some(100.0),
                work_type: "regular".into(),
                occurred_at: "2026-10-01T10:00:00".into(),
                author: "peer-b".into(),
            },
            // 异键 → 计入
            RemoteEventRow {
                assignment_key: "999".into(),
                subject: "语文".into(),
                kind: "grade".into(),
                score: Some(70.0),
                max_score: Some(100.0),
                work_type: "regular".into(),
                occurred_at: "2026-10-01T11:00:00".into(),
                author: "peer-b".into(),
            },
        ];
        let subjects = vec!["Chinese".to_string()];
        let labeled: HashSet<String> = subjects.iter().cloned().collect();
        let snap = merge_student(&stu, &local, &remote, &subjects, &labeled, "2026-09-19");
        let zh = &snap.by_subject[0];
        assert_eq!(zh.records.len(), 2, "本机 1 条 + 异键远端 1 条 = 2");
        assert!(
            !zh.records.iter().any(|r| r.raw_score == 80.0),
            "同键远端事件应被去重掉"
        );
    }

    #[test]
    fn unlabeled_bucket_absorbs_unmatched_remote_subject() {
        // 本机没录学科（只有空桶）时，远端带学科名的事件要落进空桶——
        // 否则同事补录的成绩等于没同步过来（会分成两条互不相干的序列）。
        let stu = StudentRow { id: 1, class_id: 1, student_number: "0001".into(), name: "张三".into() };
        let local = vec![SubmissionRow {
            date: "2026-09-25".into(),
            title: "练习".into(),
            exam_type: "regular".into(),
            subject: "".into(), // 老库没录学科
            status: "已交".into(),
            score: Some("85".into()),
        }];
        let remote = vec![RemoteEventRow {
            assignment_key: "2026-09-20|同事补录".into(),
            subject: "语文".into(), // 归一键 Chinese，但本机只有空桶
            kind: "grade".into(),
            score: Some(95.0),
            max_score: Some(100.0),
            work_type: "regular".into(),
            occurred_at: "2026-09-20T10:00:00".into(),
            author: "peer-b".into(),
        }];
        let subjects = vec![String::new()];
        let snap = merge_student(&stu, &local, &remote, &subjects, &HashSet::new(), "2026-09-19");
        assert_eq!(
            snap.by_subject[0].records.len(),
            2,
            "未分科桶应同时收下本机与远端成绩"
        );
    }

    #[test]
    fn labeled_bucket_rejects_other_labeled_subject() {
        // 本机只标了语文时，同事的数学卷不能塞进语文桶
        // （否则算出「同事的物理卷拉低了语文趋势」这种假结论）。
        let stu = StudentRow { id: 1, class_id: 1, student_number: "0001".into(), name: "张三".into() };
        let local = vec![SubmissionRow {
            date: "2026-09-25".into(),
            title: "语文一".into(),
            exam_type: "regular".into(),
            subject: "语文".into(),
            status: "已交".into(),
            score: Some("85".into()),
        }];
        let remote = vec![RemoteEventRow {
            assignment_key: "2026-09-20|同事的数学".into(),
            subject: "数学".into(),
            kind: "grade".into(),
            score: Some(40.0),
            max_score: Some(100.0),
            work_type: "regular".into(),
            occurred_at: "2026-09-20T10:00:00".into(),
            author: "peer-b".into(),
        }];
        // subjects 只有语文，**没有**空桶 → 远端数学无处可去
        let subjects = vec!["Chinese".to_string()];
        let labeled: HashSet<String> = subjects.iter().cloned().collect();
        let snap = merge_student(&stu, &local, &remote, &subjects, &labeled, "2026-09-19");
        assert_eq!(
            snap.by_subject[0].records.len(),
            1,
            "别的已标名学科的成绩不该混进语文序列"
        );
    }

    #[test]
    fn matching_remote_subject_lands_in_its_own_bucket() {
        // 回归测试（2026-10-03 修）：远端事件的归一键**匹配**某桶时必须落进去。
        // 曾写反成 `canon == "" || !labeled.contains(&canon)`，
        // 结果所有已标名学科的远端成绩被丢弃——
        // 张三少一条成绩，趋势斜率从 -12.50 变成 -15.00，预警文案都变了。
        let stu = StudentRow { id: 1, class_id: 1, student_number: "0001".into(), name: "张三".into() };
        let local = vec![SubmissionRow {
            date: "2026-09-25".into(),
            title: "语文一".into(),
            exam_type: "regular".into(),
            subject: "语文".into(),
            status: "已交".into(),
            score: Some("85".into()),
        }];
        let remote = vec![RemoteEventRow {
            assignment_key: "2026-09-20|同事补录".into(),
            subject: "语文".into(), // 与本机桶同科
            kind: "grade".into(),
            score: Some(95.0),
            max_score: Some(100.0),
            work_type: "regular".into(),
            occurred_at: "2026-09-20T10:00:00".into(),
            author: "peer-b".into(),
        }];
        let subjects = vec!["Chinese".to_string(), "Math".to_string()];
        let labeled: HashSet<String> = subjects.iter().cloned().collect();
        let snap = merge_student(&stu, &local, &remote, &subjects, &labeled, "2026-09-19");
        let zh = snap.by_subject.iter().find(|b| b.subject_key == "Chinese").unwrap();
        let math = snap.by_subject.iter().find(|b| b.subject_key == "Math").unwrap();
        assert_eq!(zh.records.len(), 2, "同科远端成绩应并入语文桶");
        assert_eq!(math.records.len(), 0);
        // 远端那条日期更早，排序后应排第一
        assert_eq!(zh.records[0].date, "2026-09-20");
        assert_eq!(zh.records[0].sequence, 1);
    }

    #[test]
    fn window_boundary_is_inclusive_on_since() {
        // 窗口按 `date >= since` 字符串比较。边界当天算窗口内。
        let stu = StudentRow { id: 1, class_id: 1, student_number: "0001".into(), name: "张三".into() };
        let mk = |date: &str| SubmissionRow {
            date: date.into(),
            title: format!("t{date}"),
            exam_type: "regular".into(),
            subject: "语文".into(),
            status: "未交".into(),
            score: None,
        };
        let local = vec![mk("2026-09-19"), mk("2026-09-18")]; // 边界 / 早一天
        let subjects = vec!["Chinese".to_string()];
        let snap = merge_student(
            &stu, &local, &[], &subjects, &HashSet::new(), "2026-09-19",
        );
        assert_eq!(
            snap.by_subject[0].missing_in_window, 1,
            "since 当天算窗口内，前一天不算"
        );
    }

    #[test]
    fn subjects_are_ordered_deterministically() {
        // 固定序：语文→数学→英语→其它→空桶。顺序变了会让契约测试假阳性。
        let raws = vec![
            "英语".to_string(),
            "".to_string(),
            "数学".to_string(),
            "语文".to_string(),
            "物理".to_string(),
        ];
        let snap = build_snapshot(
            ClassRow { id: 1, name: "五(3)".into(), class_uid: "c".into() },
            "c".into(),
            None,
            &raws,
            &[],
            &[],
            "2026-09-19",
        );
        assert_eq!(
            snap.subjects,
            vec!["Chinese", "Math", "English", "Other", ""],
            "学科顺序必须固定，空桶最后"
        );
    }

    #[test]
    fn subject_filter_narrows_to_one_bucket() {
        let snap = build_snapshot(
            ClassRow { id: 1, name: "五(3)".into(), class_uid: "c".into() },
            "c".into(),
            Some("数学"), // 中文写法
            &["语文".into(), "数学".into()],
            &[],
            &[],
            "2026-09-19",
        );
        assert_eq!(snap.subjects, vec!["Math"]);
    }

    #[test]
    fn snapshot_json_is_byte_stable() {
        // 契约测试的逐字节比对依赖它：同一输入两次序列化必须完全相同。
        let snap = build_snapshot(
            ClassRow { id: 1, name: "五(3)".into(), class_uid: "c".into() },
            "c".into(),
            None,
            &["语文".into()],
            &[StudentRow { id: 1, class_id: 1, student_number: "0001".into(), name: "张三".into() }],
            &[(
                vec![SubmissionRow {
                    date: "2026-09-25".into(),
                    title: "语文一".into(),
                    exam_type: "regular".into(),
                    subject: "语文".into(),
                    status: "已交".into(),
                    score: Some("85".into()),
                }],
                vec![],
            )],
            "2026-09-19",
        );
        let a = serde_json::to_string(&snap).unwrap();
        let b = serde_json::to_string(&snap).unwrap();
        assert_eq!(a, b);
    }
}