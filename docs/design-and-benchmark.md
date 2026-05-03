# novel_splitter 设计与验收记录

## 目标

- 从本地 TXT 小说中提取卷/章结构，供前端展示与确认
- 支持从 EPUB/DOCX/Markdown/HTML/PDF 提取文本并复用同一套章节解析逻辑
- 支持常见网文 TXT 的章节标题多种格式（第X章 / 纯数字 / 中英文混合 / 楔子序章番外等）
- 在 Tauri 场景中使用：Rust 后端直接读取本地大文件，避免前端读入全文件
- 尽量减少误切：允许“宽松匹配候选”但通过后验校验过滤正文误判

## 核心能力与实现概览

### 1) 章节识别：RuleSet（可叠加 + 优先级）

入口：`ParseOptions.enabled_rule_sets` + `ParseOptions.rule_set_priority`

- `StrictChapter`
  - 覆盖：`第X章/节/回/话/卷/篇/部/幕`、括号/书名号包裹（【】（）《》）、英文 `Chapter/Ch./Sec./Section/Part/Volume/Vol./Act/Episode/Ep.` + 数字
  - 额外保护：对于“不以第开头的中文章头”类型（如 `第一章 标题`、`卷一`），要求前后空行 + 非句子 + 长度阈值，否则容易把正文误判为标题
- `NumericChapter`
  - 覆盖：`197 标题`、`12：标题`、`123. 标题`、`5- 标题`、`7|标题`、以及只有数字的行（仅在前后空行时）
  - 说明：这是误判风险最高的规则集，默认依赖后验校验抑制误检
- `SpecialChapter`
  - 覆盖：楔子/序章/引子/后记/尾声/终章/完本感言/作者的话/番外（含番外序号）/Prologue/Epilogue
- `WeakTitle`
  - 覆盖：前后空行的短标题行（用于规则极差的文本）
  - 默认不启用（误判风险大）；启用后仍受长度阈值与“非句子”判断约束

匹配函数内部会返回命中的规则集与标题，便于后续做后验校验：
- `match_chapter_title_with_rule(...) -> Option<(RuleSet, String)>`

### 2) 卷（Volume）识别

- `ParseOptions.volume_patterns`：支持 “第X卷 … / 卷X …”
- 解析时维护 `current_volume`，每个章节记录 `volume` 字段
- 额外处理：卷标题行不会被计入章节候选，且不会被切入上一章节内容
- 支持两行卷头：卷号行后紧跟一行短卷名会合并为一个卷标题

### 3) 预分析（规则推荐，多段采样）

用途：在前端正式解析前，先快速判断该 TXT 可能采用哪些章节格式，从而推荐启用的 `RuleSet` 集合。

- API：`suggest_rule_sets_from_path_multi(path, options, segments, segment_bytes, max_lines_per_segment)`
- 策略：在文件头/中/尾抽样（按字节偏移），每段读 `segment_bytes`，最多取 `max_lines_per_segment` 行，统计各 RuleSet 命中数，推荐命中>0的规则集
- 示例程序：`cargo run --quiet --example suggest -- "<path>" [segments] [segment_bytes] [max_lines_per_segment]`

### 4) 后验校验（过滤误判）

目的：解决“宽松规则会把正文列表项/数字行误判为章节”的问题。

当前实现重点在 `NumericChapter`：
- 先生成候选列表 `HeaderCandidate { line, title, rule_set, volume }`
- 仅对 `NumericChapter` 做序列校验：必须落在“递增或重复（用于同章多标题）且跳步不大”的序列中，才保留
  - `ParseOptions.numeric_validate_min_run`：最短连续长度（默认 3）
  - `ParseOptions.numeric_validate_max_step`：最大跳步（默认 2）
- 对非常接近的重复编号候选进行去重（例如同一处同时出现 `440 番外三` 与 `第440章 …`）

开启方式：
- `ParseOptions.enable_post_validate = true`（默认开启）

### 5) 编码探测与解码（避免中文 TXT 被误判成 windows-1252）

依赖：
- `chardetng`：基础探测
- `encoding_rs`：编码解码
- `encoding_rs_io`：将文件 reader 转成 UTF-8 reader，实现流式读取

实现策略：
- 若存在 UTF-8 BOM 或者样本可被 `utf8` 直接解码，则直接判定 UTF-8
- 若 `chardetng` 猜成 `windows-1252/ISO-8859-1`（对中文 TXT 常见误判），则尝试用 GB18030/GBK/Big5 解码样本，按“汉字比例”选择更合理的编码

## 核心 API

- `parse_outline_from_path(path, options, on_progress) -> Result<NovelOutline, String>`
  - 默认开启后验校验
  - 返回：编码、卷列表、章节列表（含 `start_line/end_line/preview`）
- `parse_outline_from_document_path(path, options, on_progress) -> Result<NovelOutline, String>`
  - 按扩展名自动识别输入格式：txt/epub/docx/md/html/pdf
  - 对非 TXT：先抽取文本并生成“合成 TXT”（用卷/章标题行做边界），再复用现有解析器
  - EPUB：优先读取 TOC（`toc.ncx` / `nav.xhtml`）生成章节标题与顺序
- `parse_outline_from_document_dir(dir, options, on_progress) -> Result<DocumentDirImport, String>`
  - 递归扫描目录内的章节文件（txt/epub/docx/md/html/pdf），按相对路径“自然排序”合并
  - 若存在 `manifest.txt` / `toc.txt` / `index.txt`：优先按清单文件列出的相对路径顺序合并，其余文件再按自然排序追加
  - 默认映射：目录=卷、文件=章；卷名取目录名，章名取文件名（stem）
  - 返回 `DocumentDirImport { merged_path, outline }`，其中 `merged_path` 是内部生成的合成 TXT（便于 split/debug）
  - 说明：内部会使用特殊标记 `@@V` / `@@C` 生成稳定边界，并禁用后验校验（避免对合成编号做 numeric 校验）
- 面向 Tauri 的“一步到位”入口（保留 merged_path 供预览/调参重跑/后续 split）
  - `import_document(path, options, on_progress) -> Result<DocumentImport, String>`
  - `import_document_with_diagnose(path, options, diag_options, on_progress) -> Result<DocumentImportWithDiagnose, String>`
  - `import_document_dir_with_diagnose(dir, options, diag_options, on_progress) -> Result<DocumentDirImportWithDiagnose, String>`
- `parse_outline_from_path_validated(...)`：显式走“后验校验”的版本（内部被 `parse_outline_from_path` 调用）
- `split_to_dir(path, outline, out_dir) -> Result<Vec<PathBuf>, String>`
  - 按行号二次流式读取落盘（避免整本读入内存）
- `suggest_rule_sets_from_path_multi(...) -> Result<RuleSetSuggestion, String>`
  - 多段采样规则推荐
- 诊断（供 Tauri 直接调用/序列化）
  - `diagnose_path(path, parse_options, diag_options) -> Result<DiagnoseReport, String>`
  - `diagnose_dir(dir, parse_options, diag_options) -> Result<Vec<DiagnoseReport>, String>`
  - `DiagnoseReport`/`DiagnoseOptions` 为公开结构体，字段与 examples 的 `--json` 输出一致

## 测试与验收方式

### 单元测试

运行：
- `cargo test`

覆盖点：
- UTF-8 与 GBK 文件的识别与解析
- 常见章节格式组合（括号包裹、冒号标题、纯数字标题、番外/楔子等）
- numeric 后验校验：过滤正文里的孤立数字行

测试文件：
- `tests/split.rs`

### 示例程序（建议验收入口）

1) 输出章节概览（头/尾 5 条）
- `cargo run --quiet --example inspect -- "<txt_path>"`

2) 预分析（规则推荐，多段采样）
- `cargo run --quiet --example suggest -- "<txt_path>"`

3) 批量基准（tests 目录全部 TXT）
- `cargo run --quiet --example bench`
  - 输出每本：编码、卷数、章节数（raw vs validated）、耗时（suggest/raw/validated）

4) 分析 dropped（raw 有但 validated 被过滤）
- `cargo run --quiet --example dropped`
  - 打印被丢弃候选的行号、标题、以及前后文（用于判断“误检”还是“误删”）

5) 单本诊断（支持 JSON）
- `cargo run --quiet --example diagnose -- "<txt_path>"`
- `cargo run --quiet --example diagnose -- "<txt_path>" --json`
- `cargo run --quiet --example diagnose -- "<txt_path>" --json /tmp/report.json`

6) 批量诊断（目录扫描 TXT，支持 JSON）
- `cargo run --quiet --example diagnose_dir -- "<dir>"`
- `cargo run --quiet --example diagnose_dir -- "<dir>" --json`
- `cargo run --quiet --example diagnose_dir -- "<dir>" --json /tmp/reports.json`

7) 导入任意文档/目录（多格式）
- 单文件（txt/epub/docx/md/html/pdf）：
  - `cargo run --quiet --example inspect_doc -- "<path>"`
- 目录递归（目录=卷、文件=章）：
  - `cargo run --quiet --example inspect_doc -- "<dir>"`
  - 可选：在目录根部放置 `toc.txt`（每行一个相对路径）控制章节合并顺序

### 诊断 JSON 字段（简要）

- `ms.suggest/raw_parse/validated_parse`：预分析与解析耗时（毫秒）
- `chapters.raw/validated/dropped/dropped_ratio`：章节数对比与 drop 比例
- `title_types.numeric_no_title/numeric_with_title/non_numeric`：标题类型分布（基于标题字符串的轻量统计）
- `chapter_lines.min/avg/max/sum`：每章行数统计（validated）
- `suggested_rule_sets` / `suggest_stats`：预分析推荐及命中统计
- `dropped_samples`：被过滤候选的样例（最多 30/50 条，便于快速确认是否误删）
- `anomalies`：基于可提取到的章节数字（第N章）的缺章/倒序/重复提示（启发式）
- `health.score`：0..100 的健康度评分
- `health.recommendations`：可执行的调参/排查建议

## tests 目录实测结果摘要（本仓库数据）

批量脚本：`cargo run --quiet --example bench`

输出字段：
- `suggest`：预分析耗时（多段采样）
- `raw_parse`：不启用后验校验
- `validated_parse`：启用后验校验
- `chapters raw/validated/dropped`：章节数量对比

### 结果（同一次运行）

- 峨眉祖师.txt
  - encoding=gb18030, volumes=10
  - chapters raw=1699 validated=1699 dropped=0
  - ms suggest=324 raw_parse=4053 validated_parse=4335
- 弑仙.txt
  - encoding=GBK, volumes=2
  - chapters raw=2 validated=2 dropped=0
  - ms suggest=399 raw_parse=788 validated_parse=838
- 我在废土世界扫垃圾.txt
  - encoding=UTF-8, volumes=1
  - chapters raw=468 validated=454 dropped=14
  - ms suggest=155 raw_parse=2036 validated_parse=2117
  - dropped 分析结论：全部属于正文列表项/长句误检，应该丢（详见 `cargo run --example dropped` 输出）
- 晚明.txt
  - encoding=GBK, volumes=12
  - chapters raw=596 validated=596 dropped=0
  - ms suggest=366 raw_parse=1415 validated_parse=1531
- 永恒圣王.txt
  - encoding=gb18030, volumes=1
  - chapters raw=3383 validated=3383 dropped=0
  - ms suggest=263 raw_parse=7687 validated_parse=7927

总耗时：
- total_ms suggest=1508 raw_parse=15981 validated_parse=16751

## 已知限制与后续方向

- 两行章头已支持（中/英/纯数字）。纯数字两行章头默认带“全局阈值保护”，见 `ParseOptions.two_line_numeric_min_occurrences`。
- 标题归一化为可选开关：`ParseOptions.normalize_titles`（用于去装饰符、合并空白、去掉数字前导零等）
- `WeakTitle` 规则属于兜底策略，默认不启用；启用后仍建议结合后验校验与人工确认
