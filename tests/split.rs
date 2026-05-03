use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use novel_splitter::{parse_outline_from_path, split_to_dir, ParseOptions};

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
fn utf8_parse_and_split() {
    let dir = mk_temp_dir("novel_splitter_utf8");
    let input = dir.join("book.txt");
    let out = dir.join("out");

    let content = concat!(
        "第一卷 初出茅庐\n",
        "第1章 开始\n",
        "这里是第一章内容\n",
        "\n",
        "第2章 继续\n",
        "这是第二章内容\n",
        "第二卷 风起云涌\n",
        "第3章 第三\n",
        "这是第三章内容\n",
    );
    write_utf8(&input, content);

    let mut options = ParseOptions::default();
    options.include_preface_if_any = false;

    let outline = parse_outline_from_path(&input, &options, |_| {}).unwrap();
    assert_eq!(outline.chapters.len(), 3);
    assert_eq!(outline.volumes.len(), 3);
    assert_eq!(outline.chapters[0].volume, "第一卷 初出茅庐");
    assert_eq!(outline.chapters[2].volume, "第二卷 风起云涌");

    let outputs = split_to_dir(&input, &outline, &out).unwrap();
    assert_eq!(outputs.len(), 3);

    let second = fs::read_to_string(&outputs[1]).unwrap();
    assert!(second.contains("第2章 继续"));
    assert!(!second.contains("第二卷 风起云涌"));
}

#[test]
fn gbk_decode_and_match() {
    let dir = mk_temp_dir("novel_splitter_gbk");
    let input = dir.join("book_gbk.txt");

    let content = concat!(
        "第一卷 少年时\n",
        "第1章 少年归来\n",
        "这是一段正文。\n",
    );

    let (bytes, _, _) = encoding_rs::GBK.encode(content);
    fs::write(&input, &bytes).unwrap();

    let mut options = ParseOptions::default();
    options.include_preface_if_any = false;
    let outline = parse_outline_from_path(&input, &options, |_| {}).unwrap();
    assert_eq!(outline.chapters.len(), 1);
    assert!(outline.chapters[0].title.contains("第1章"));
}

#[test]
fn various_heading_forms() {
    let dir = mk_temp_dir("novel_splitter_various");
    let input = dir.join("book.txt");
    let out = dir.join("out");

    let content = concat!(
        "楔子\n",
        "这是一段楔子内容\n",
        "【第1章】 起步\n",
        "这里是第一章正文\n",
        "第2章：冒号标题\n",
        "这里是第二章正文\n",
        "3 纯数字标题\n",
        "这里是第三章正文\n",
        "番外1\n",
        "番外内容\n",
    );
    write_utf8(&input, content);

    let mut options = ParseOptions::default();
    options.enable_post_validate = false;
    options.include_preface_if_any = false;

    let outline = parse_outline_from_path(&input, &options, |_| {}).unwrap();
    assert_eq!(outline.chapters.len(), 5);
    assert_eq!(outline.chapters[0].title, "楔子");
    assert_eq!(outline.chapters[1].title, "第1章 起步");
    assert_eq!(outline.chapters[2].title, "第2章 冒号标题");
    assert_eq!(outline.chapters[3].title, "第3章 纯数字标题");
    assert_eq!(outline.chapters[4].title, "番外1");

    let outputs = split_to_dir(&input, &outline, &out).unwrap();
    assert_eq!(outputs.len(), 5);
}

#[test]
fn more_heading_forms() {
    let dir = mk_temp_dir("novel_splitter_more_forms");
    let input = dir.join("book.txt");
    let out = dir.join("out");

    let content = concat!(
        "第一章 无第\n",
        "\n",
        "这里是正文\n",
        "12：冒号\n",
        "这里是正文\n",
        "123. 点号\n",
        "这里是正文\n",
        "5- 横线\n",
        "这里是正文\n",
        "7|竖线\n",
        "这里是正文\n",
        "\n",
        "8\n",
        "\n",
        "这里是正文\n",
        "Ch. 9 Title\n",
        "这里是正文\n",
        "Sec 10 Title\n",
        "这里是正文\n",
    );
    write_utf8(&input, content);

    let mut options = ParseOptions::default();
    options.enable_post_validate = false;
    options.include_preface_if_any = false;

    let outline = parse_outline_from_path(&input, &options, |_| {}).unwrap();
    assert_eq!(outline.chapters.len(), 8);
    assert_eq!(outline.chapters[0].title, "第一章 无第");
    assert_eq!(outline.chapters[1].title, "第12章 冒号");
    assert_eq!(outline.chapters[2].title, "第123章 点号");
    assert_eq!(outline.chapters[3].title, "第5章 横线");
    assert_eq!(outline.chapters[4].title, "第7章 竖线");
    assert_eq!(outline.chapters[5].title, "第8章");
    assert_eq!(outline.chapters[6].title, "第9章 Title");
    assert_eq!(outline.chapters[7].title, "第10章 Title");

    let outputs = split_to_dir(&input, &outline, &out).unwrap();
    assert_eq!(outputs.len(), 8);
}

#[test]
fn numeric_post_validate_filters_isolated() {
    let dir = mk_temp_dir("novel_splitter_numeric_validate");
    let input = dir.join("book.txt");

    let content = concat!(
        "100 标题一\n",
        "这里是正文\n",
        "101 标题二\n",
        "这里是正文\n",
        "102 标题三\n",
        "这里是正文\n",
        "\n",
        "8\n",
        "\n",
        "这只是正文里的一个数字行，不应当被当作章节\n",
    );
    write_utf8(&input, content);

    let mut options = ParseOptions::default();
    options.include_preface_if_any = false;
    options.numeric_validate_min_run = 3;

    let outline = parse_outline_from_path(&input, &options, |_| {}).unwrap();
    assert_eq!(outline.chapters.len(), 3);
    assert_eq!(outline.chapters[0].title, "第100章 标题一");
    assert_eq!(outline.chapters[2].title, "第102章 标题三");
    assert!(!outline.chapters.iter().any(|c| c.title == "第8章"));
}

#[test]
fn two_line_heading_merge() {
    let dir = mk_temp_dir("novel_splitter_two_line");
    let input = dir.join("book.txt");

    let content = concat!(
        "第1章\n",
        "新工作\n",
        "这里是第一章正文\n",
        "\n",
        "第2章\n",
        "工作\n",
        "这里是第二章正文\n",
    );
    write_utf8(&input, content);

    let mut options = ParseOptions::default();
    options.include_preface_if_any = false;
    options.enable_post_validate = false;

    let outline = parse_outline_from_path(&input, &options, |_| {}).unwrap();
    assert_eq!(outline.chapters.len(), 2);
    assert_eq!(outline.chapters[0].title, "第1章 新工作");
    assert_eq!(outline.chapters[1].title, "第2章 工作");
}

#[test]
fn two_line_heading_merge_english() {
    let dir = mk_temp_dir("novel_splitter_two_line_en");
    let input = dir.join("book.txt");

    let content = concat!(
        "Chapter 1\n",
        "New Work\n",
        "text\n",
        "Ch. 2\n",
        "Work\n",
        "text\n",
    );
    write_utf8(&input, content);

    let mut options = ParseOptions::default();
    options.include_preface_if_any = false;
    options.enable_post_validate = false;

    let outline = parse_outline_from_path(&input, &options, |_| {}).unwrap();
    assert_eq!(outline.chapters.len(), 2);
    assert_eq!(outline.chapters[0].title, "第1章 New Work");
    assert_eq!(outline.chapters[1].title, "第2章 Work");
}

#[test]
fn two_line_heading_merge_numeric_only() {
    let dir = mk_temp_dir("novel_splitter_two_line_num_only");
    let input = dir.join("book.txt");

    let content = concat!(
        "1\n",
        "标题一\n",
        "text\n",
        "2\n",
        "标题二\n",
        "text\n",
        "3\n",
        "标题三\n",
        "text\n",
    );
    write_utf8(&input, content);

    let mut options = ParseOptions::default();
    options.include_preface_if_any = false;
    options.enable_post_validate = false;

    let outline = parse_outline_from_path(&input, &options, |_| {}).unwrap();
    assert_eq!(outline.chapters.len(), 3);
    assert_eq!(outline.chapters[0].title, "第1章 标题一");
    assert_eq!(outline.chapters[1].title, "第2章 标题二");
    assert_eq!(outline.chapters[2].title, "第3章 标题三");
}

#[test]
fn two_line_heading_merge_numeric_only_threshold() {
    let dir = mk_temp_dir("novel_splitter_two_line_num_only_threshold");
    let input = dir.join("book.txt");

    let content = concat!(
        "1\n",
        "标题一\n",
        "text\n",
        "2\n",
        "标题二\n",
        "text\n",
    );
    write_utf8(&input, content);

    let mut options = ParseOptions::default();
    options.include_preface_if_any = false;
    options.enable_post_validate = false;
    options.two_line_numeric_min_occurrences = 3;

    let outline = parse_outline_from_path(&input, &options, |_| {}).unwrap();
    assert_eq!(outline.chapters.len(), 0);
}

#[test]
fn two_line_volume_merge() {
    let dir = mk_temp_dir("novel_splitter_two_line_volume");
    let input = dir.join("book.txt");

    let content = concat!(
        "第1卷\n",
        "风起云涌\n",
        "第1章\n",
        "开篇\n",
        "正文\n",
    );
    write_utf8(&input, content);

    let mut options = ParseOptions::default();
    options.include_preface_if_any = false;
    options.enable_post_validate = false;

    let outline = parse_outline_from_path(&input, &options, |_| {}).unwrap();
    assert!(outline.volumes.iter().any(|v| v.title == "第1卷 风起云涌"));
    assert_eq!(outline.chapters.len(), 1);
    assert_eq!(outline.chapters[0].volume, "第1卷 风起云涌");
    assert_eq!(outline.chapters[0].title, "第1章 开篇");
}

#[test]
fn normalize_titles_option() {
    let dir = mk_temp_dir("novel_splitter_normalize_titles");
    let input = dir.join("book.txt");

    let content = concat!(
        "【第001章】   标题  \n",
        "正文\n",
    );
    write_utf8(&input, content);

    let mut options = ParseOptions::default();
    options.include_preface_if_any = false;
    options.enable_post_validate = false;
    options.normalize_titles = true;

    let outline = parse_outline_from_path(&input, &options, |_| {}).unwrap();
    assert_eq!(outline.chapters.len(), 1);
    assert_eq!(outline.chapters[0].title, "第1章 标题");
}
