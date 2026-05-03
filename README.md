# novel_splitter

一个用于 TXT 小说（如笔趣阁风格）解析卷/章结构并按章节落盘切分的 Rust 库。

## 用法

```rust
use novel_splitter::{parse_outline_from_path, split_to_dir, ParseOptions};

let mut opt = ParseOptions::default();
opt.include_preface_if_any = false;

let outline = parse_outline_from_path("book.txt", &opt, |_| {})?;
let outputs = split_to_dir("book.txt", &outline, "out_dir")?;
```

## 设计要点

- 先扫描一遍生成 `NovelOutline`（包含卷/章、起止行号、preview），适合发给前端展示 Tree View 让用户确认
- 用户确认后再按行号二次流式读取切分落盘，避免一次性把大文件读进内存

