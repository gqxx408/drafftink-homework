# hub-core 测试：属性测试（warning_model）

| 文件 | 主题 | 说明 |
|---|---|---|
| `property_warning_model.rs` | 属性测试（proptest） | 对预警数学模型做随机输入的不变式验证 |

## E. 属性测试

用 `proptest` 生成随机输入，验证 `warning_model` 的关键不变式。失败时打印可复现的最小反例。

> 运行参数：`ProptestConfig::with_cases(512)`（每个属性测 512 个随机用例）。

| 测试 | 不变式 |
|---|---|
| `never_panics_on_arbitrary_input` | 任意记录的分数序列 / 班级统计 / 缺交 / 总作业 / 年级（0-13）都不 panic；预警类型仅限 Performance / Consistency |
| `no_panic_when_no_assignments` | 总作业数为 0 或班级样本为空时也不 panic |
| `consistency_severity_is_always_medium` | 只要触发 Consistency，`severity` 恒为 `Medium`（**绝不升级到 High**，伦理红线，配 hitcount≥1 的作业+考试样本） |
| `cold_start_entry_grade_single_record_never_warns` | 上海 5+4 学段起始年级（1/6/10）首条成绩绝不触发性能预警（冷启动）。`Sequence` 修复为 1.. 保证冷启动语义 |

## 待修清单

无已知缺陷。若未来改动预警模型，`consistency_severity_is_always_medium` 会立即捕获「一致性升级到 High」的回归。