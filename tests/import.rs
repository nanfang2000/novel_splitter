use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use novel_splitter::{parse_outline_from_document_path, ParseOptions};

fn mk_temp_dir(prefix: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    p.push(format!("{}_{}_{}", prefix, std::process::id(), n));
    fs::create_dir_all(&p).unwrap();
    p
}

fn write_utf8(path: &Path, s: &str) {
    fs::write(path, s.as_bytes()).unwrap();
}

#[test]
fn import_markdown_headings() {
    let dir = mk_temp_dir("novel_splitter_import_md");
    let input = dir.join("book.md");
    let content = concat!(
        "# 卷一\n",
        "intro\n",
        "## 第一章 开始\n",
        "正文\n",
        "## 第二章 继续\n",
        "正文\n",
    );
    write_utf8(&input, content);

    let mut options = ParseOptions::default();
    options.include_preface_if_any = false;
    options.enable_post_validate = false;
    options.normalize_titles = true;

    let outline = parse_outline_from_document_path(&input, &options, |_| {}).unwrap();
    assert_eq!(outline.chapters.len(), 2);
    assert!(outline.volumes.iter().any(|v| v.title.contains("卷")));
}

#[test]
fn import_html_headings() {
    let dir = mk_temp_dir("novel_splitter_import_html");
    let input = dir.join("book.html");
    let content = concat!(
        "<html><body>",
        "<h1>卷一</h1>",
        "<h2>第一章 开始</h2><p>正文</p>",
        "<h2>第二章 继续</h2><p>正文</p>",
        "</body></html>",
    );
    write_utf8(&input, content);

    let mut options = ParseOptions::default();
    options.include_preface_if_any = false;
    options.enable_post_validate = false;

    let outline = parse_outline_from_document_path(&input, &options, |_| {}).unwrap();
    assert_eq!(outline.chapters.len(), 2);
}

