use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
};

use chardetng::EncodingDetector;
use encoding_rs::Encoding;
use encoding_rs_io::DecodeReaderBytesBuilder;
use regex::Regex;
use serde::{Deserialize, Serialize};

mod import;

pub use import::{
    import_document, import_document_dir_with_diagnose, import_document_with_diagnose,
    parse_outline_from_document_dir, parse_outline_from_document_path, DocumentDirImport,
    DocumentDirImportWithDiagnose, DocumentImport, DocumentImportWithDiagnose, SourceFormat,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleSet {
    StrictChapter,
    NumericChapter,
    SpecialChapter,
    WeakTitle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleSetStat {
    pub rule_set: RuleSet,
    pub hits: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleSetSuggestion {
    pub recommended: Vec<RuleSet>,
    pub stats: Vec<RuleSetStat>,
    pub encoding: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ParseOptions {
    pub volume_patterns: Vec<String>,
    pub chapter_patterns: Vec<String>,
    pub numeric_chapter_patterns: Vec<String>,
    pub special_chapter_patterns: Vec<String>,
    pub enabled_rule_sets: Vec<RuleSet>,
    pub rule_set_priority: Vec<RuleSet>,
    pub preview_chars: usize,
    pub max_header_chars: usize,
    pub weak_title_min_len: usize,
    pub weak_title_max_len: usize,
    pub enable_post_validate: bool,
    pub numeric_validate_min_run: u32,
    pub numeric_validate_max_step: u32,
    pub two_line_title_max_len: usize,
    pub two_line_numeric_min_occurrences: u32,
    pub normalize_titles: bool,
    pub default_volume: String,
    pub preface_title: String,
    pub include_preface_if_any: bool,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            volume_patterns: vec![
                r"(?m)^\s*第([零〇一二三四五六七八九十百千万兩两壹贰叁肆伍陆柒捌玖拾佰百仟千萬万\d]+)卷\s*(.*)\s*$"
                    .to_string(),
                r"(?m)^\s*卷([零〇一二三四五六七八九十百千万兩两壹贰叁肆伍陆柒捌玖拾佰百仟千萬万\d]+)\s*(.*)\s*$"
                    .to_string(),
            ],
            chapter_patterns: vec![
                r"(?m)^\s*[【\[(（《]?\s*第([零〇一二三四五六七八九十百千万兩两壹贰叁肆伍陆柒捌玖拾佰百仟千萬万\d]+)\s*([章节回话節节篇部卷幕])\s*[】》\])）]?\s*(.*)\s*$"
                    .to_string(),
                r"(?m)^\s*[【\[(（《]?\s*([零〇一二三四五六七八九十百千万兩两壹贰叁肆伍陆柒捌玖拾佰百仟千萬万]+)\s*([章节回话節节篇部卷幕])\s*[】》\])）]?\s*(.*)\s*$"
                    .to_string(),
                r"(?im)^\s*(?:chapter|ch\.?|sec\.?|section|part|volume|vol\.?|act|episode|ep\.?)\s*([0-9]{1,5})\s*[:：\-—.．]*\s*(.*)\s*$"
                    .to_string(),
            ],
            numeric_chapter_patterns: vec![
                r"(?m)^\s*([0-9]{1,5})\s+(.+?)\s*$".to_string(),
                r"(?m)^\s*([0-9]{1,5})\s*[:：\-—.．|｜、]\s*(.+?)\s*$".to_string(),
                r"(?m)^\s*([0-9]{1,5})\s*[.．]\s*(.+?)\s*$".to_string(),
                r"(?m)^\s*([0-9]{1,5})\s*$".to_string(),
            ],
            special_chapter_patterns: vec![
                r"(?m)^\s*(楔子|序章|序|引子|前言|后记|尾声|终章|完本感言|作者的话)\s*$".to_string(),
                r"(?m)^\s*(番外)\s*$".to_string(),
                r"(?m)^\s*(番外\s*[一二三四五六七八九十百千万\d]+.*)\s*$".to_string(),
                r"(?m)^\s*(Prologue|Epilogue)\s*$".to_string(),
            ],
            preview_chars: 240,
            max_header_chars: 120,
            weak_title_min_len: 1,
            weak_title_max_len: 26,
            enable_post_validate: true,
            numeric_validate_min_run: 3,
            numeric_validate_max_step: 2,
            two_line_title_max_len: 40,
            two_line_numeric_min_occurrences: 3,
            normalize_titles: false,
            enabled_rule_sets: vec![
                RuleSet::StrictChapter,
                RuleSet::NumericChapter,
                RuleSet::SpecialChapter,
            ],
            rule_set_priority: vec![
                RuleSet::StrictChapter,
                RuleSet::NumericChapter,
                RuleSet::SpecialChapter,
                RuleSet::WeakTitle,
            ],
            default_volume: "作品正文".to_string(),
            preface_title: "前言".to_string(),
            include_preface_if_any: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovelOutline {
    pub encoding: String,
    pub chapters: Vec<ChapterMeta>,
    pub volumes: Vec<VolumeMeta>,
    pub total_lines: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VolumeMeta {
    pub title: String,
    pub order: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChapterMeta {
    pub order: u32,
    pub volume: String,
    pub title: String,
    pub start_line: u64,
    pub end_line: u64,
    pub preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ProgressEvent {
    Started,
    VolumeFound { title: String, line: u64 },
    ChapterFound { title: String, line: u64 },
    Done { chapters: u32, lines: u64 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnoseMs {
    pub suggest: u128,
    pub raw_parse: u128,
    pub validated_parse: u128,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnoseChapters {
    pub raw: usize,
    pub validated: usize,
    pub dropped: u32,
    pub dropped_ratio: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnoseTitleTypes {
    pub numeric_no_title: u32,
    pub numeric_with_title: u32,
    pub non_numeric: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnoseChapterLines {
    pub min: u64,
    pub avg: u64,
    pub max: u64,
    pub sum: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnoseDroppedSample {
    pub line: u64,
    pub count: u32,
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnoseHealth {
    pub score: u32,
    pub recommendations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnoseReport {
    pub file: String,
    pub encoding: String,
    pub volumes: usize,
    pub ms: DiagnoseMs,
    pub chapters: DiagnoseChapters,
    pub title_types: DiagnoseTitleTypes,
    pub chapter_lines: DiagnoseChapterLines,
    pub suggested_rule_sets: Vec<String>,
    pub suggest_stats: Vec<RuleSetStat>,
    pub dropped_samples: Vec<DiagnoseDroppedSample>,
    pub anomalies: Vec<String>,
    pub health: DiagnoseHealth,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DiagnoseOptions {
    pub suggest_segments: u32,
    pub suggest_segment_bytes: usize,
    pub suggest_max_lines_per_segment: u64,
    pub dropped_samples_limit: usize,
    pub anomalies_limit: usize,
    pub max_scan_lines_for_dropped_text: u64,
}

impl Default for DiagnoseOptions {
    fn default() -> Self {
        Self {
            suggest_segments: 3,
            suggest_segment_bytes: 256 * 1024,
            suggest_max_lines_per_segment: 2000,
            dropped_samples_limit: 50,
            anomalies_limit: 20,
            max_scan_lines_for_dropped_text: u64::MAX,
        }
    }
}

#[derive(Debug, Clone)]
struct HeaderCandidate {
    line: u64,
    volume: String,
    title: String,
    rule_set: RuleSet,
}

#[derive(Debug, Clone)]
struct VolumeMark {
    line: u64,
    title: String,
}

fn sniff_encoding(path: &Path) -> io::Result<&'static Encoding> {
    let mut f = File::open(path)?;
    let mut buf = vec![0u8; 64 * 1024];
    let n = f.read(&mut buf)?;
    buf.truncate(n);

    if buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Ok(encoding_rs::UTF_8);
    }

    if std::str::from_utf8(&buf).is_ok() {
        return Ok(encoding_rs::UTF_8);
    }

    let mut det = EncodingDetector::new();
    det.feed(&buf, true);
    let guessed = det.guess(None, true);

    let name = guessed.name();
    if matches!(name, "windows-1252" | "ISO-8859-1") {
        let candidates = [
            encoding_rs::GB18030,
            encoding_rs::GBK,
            encoding_rs::BIG5,
            guessed,
        ];

        let mut best = guessed;
        let mut best_score = 0f32;
        for enc in candidates {
            let (cow, _, _) = enc.decode(&buf);
            let s = cow.as_ref();
            let cjk = s
                .chars()
                .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
                .count();
            let score = cjk as f32 / s.chars().count().max(1) as f32;
            if score > best_score {
                best_score = score;
                best = enc;
            }
        }

        if best_score >= 0.1 {
            return Ok(best);
        }
    }

    Ok(guessed)
}

fn open_decoded_reader(path: &Path, enc: &'static Encoding) -> io::Result<Box<dyn BufRead>> {
    let f = File::open(path)?;
    let transcoded = DecodeReaderBytesBuilder::new()
        .encoding(Some(enc))
        .build(f);
    Ok(Box::new(BufReader::new(transcoded)))
}

fn compile_patterns(patterns: &[String]) -> Result<Vec<Regex>, regex::Error> {
    patterns.iter().map(|p| Regex::new(p)).collect()
}

fn sanitize_filename(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => out.push('_'),
            c if c.is_control() => out.push('_'),
            c => out.push(c),
        }
    }
    let trimmed = out.trim().to_string();
    if trimmed.is_empty() {
        "untitled".to_string()
    } else {
        trimmed
    }
}

fn take_preview(preview: &mut String, line: &str, preview_chars: usize) {
    if preview.chars().count() >= preview_chars {
        return;
    }
    let t = line.trim();
    if t.is_empty() {
        return;
    }
    if !preview.is_empty() {
        preview.push('\n');
    }
    let remain = preview_chars.saturating_sub(preview.chars().count());
    let chunk: String = t.chars().take(remain).collect();
    preview.push_str(&chunk);
}

fn trim_tail(s: &str) -> &str {
    s.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, ':' | '：' | '、' | '.' | '．' | '-' | '—' | '~' | '～')
    })
}

fn is_enabled(rule_set: RuleSet, enabled: &[RuleSet]) -> bool {
    enabled.iter().any(|r| *r == rule_set)
}

fn is_sentence_like(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(
            c,
            '。' | '，' | '、' | '！' | '？' | '；' | '：' | ',' | '.' | '!' | '?' | ';' | ':'
        )
    })
}

fn match_strict_chapter(line: &str, options: &ParseOptions, res: &[Regex]) -> Option<String> {
    for re in res {
        if let Some(cap) = re.captures(line) {
            let a = cap.get(1).map(|m| m.as_str()).unwrap_or("").trim();
            let group2 = cap.get(2).map(|m| m.as_str()).unwrap_or("").trim();

            let (kind, tail) = if cap.len() >= 4
                && group2.chars().count() == 1
                && "章节回".contains(group2)
            {
                (
                    group2,
                    trim_tail(cap.get(3).map(|m| m.as_str()).unwrap_or("").trim()),
                )
            } else {
                ("章", trim_tail(group2))
            };

            let title = if tail.is_empty() {
                format!("第{}{}", a, kind)
            } else {
                format!("第{}{} {}", a, kind, tail)
            };
            return Some(normalize_title(&title, options));
        }
    }
    None
}

fn match_numeric_chapter(
    line: &str,
    prev_blank: bool,
    next_blank: bool,
    options: &ParseOptions,
    res: &[Regex],
) -> Option<String> {
    for re in res {
        if let Some(cap) = re.captures(line) {
            let a = cap.get(1).map(|m| m.as_str()).unwrap_or("").trim();
            let b = trim_tail(cap.get(2).map(|m| m.as_str()).unwrap_or("").trim());
            if a.is_empty() {
                continue;
            }
            if b.is_empty() && !(prev_blank && next_blank) {
                continue;
            }
            if b.is_empty() && line.trim().chars().count() > options.weak_title_max_len {
                continue;
            }
            let title = if b.is_empty() {
                format!("第{}章", a)
            } else {
                format!("第{}章 {}", a, b)
            };
            return Some(normalize_title(&title, options));
        }
    }
    None
}

fn match_special_chapter(line: &str, res: &[Regex]) -> Option<String> {
    for re in res {
        if let Some(cap) = re.captures(line) {
            let title = cap.get(1).map(|m| m.as_str()).unwrap_or(line).trim();
            if !title.is_empty() {
                return Some(title.to_string());
            }
        }
    }
    None
}

fn match_weak_title(
    line: &str,
    prev_blank: bool,
    next_blank: bool,
    options: &ParseOptions,
) -> Option<String> {
    if !(prev_blank && next_blank) {
        return None;
    }
    let t = line.trim();
    if t.is_empty() {
        return None;
    }
    let len = t.chars().count();
    if len < options.weak_title_min_len || len > options.weak_title_max_len {
        return None;
    }
    if is_sentence_like(t) {
        return None;
    }
    Some(t.to_string())
}

fn match_chapter_title(
    line: &str,
    prev_blank: bool,
    next_blank: bool,
    options: &ParseOptions,
    strict_res: &[Regex],
    numeric_res: &[Regex],
    special_res: &[Regex],
) -> Option<String> {
    match_chapter_title_with_rule(
        line,
        prev_blank,
        next_blank,
        options,
        strict_res,
        numeric_res,
        special_res,
    )
    .map(|(_, t)| t)
}

fn match_chapter_title_with_rule(
    line: &str,
    prev_blank: bool,
    next_blank: bool,
    options: &ParseOptions,
    strict_res: &[Regex],
    numeric_res: &[Regex],
    special_res: &[Regex],
) -> Option<(RuleSet, String)> {
    if line.chars().count() > options.max_header_chars {
        return None;
    }

    for rule_set in &options.rule_set_priority {
        if !is_enabled(*rule_set, &options.enabled_rule_sets) {
            continue;
        }
        match rule_set {
            RuleSet::StrictChapter => {
                if let Some(t) = match_strict_chapter(line, options, strict_res) {
                    let trimmed = line.trim_start();
                    let trimmed = trimmed.trim_start_matches(|c: char| "【[（(《".contains(c));
                    let is_prefixed = trimmed.starts_with('第');
                    let bytes = trimmed.as_bytes();
                    let is_en = bytes.len() >= 2
                        && bytes[0].is_ascii_alphabetic()
                        && bytes[1].is_ascii_alphabetic()
                        && matches!(
                            (bytes[0].to_ascii_lowercase(), bytes[1].to_ascii_lowercase()),
                            (b'c', b'h')
                                | (b's', b'e')
                                | (b'p', b'a')
                                | (b'v', b'o')
                                | (b'a', b'c')
                                | (b'e', b'p')
                        );

                    if !is_prefixed && !is_en {
                        if !(prev_blank && next_blank) {
                            continue;
                        }
                        let tline = line.trim();
                        if is_sentence_like(tline) {
                            continue;
                        }
                        if tline.chars().count() > options.weak_title_max_len {
                            continue;
                        }
                    }
                    return Some((*rule_set, t));
                }
            }
            RuleSet::NumericChapter => {
                if let Some(t) =
                    match_numeric_chapter(line, prev_blank, next_blank, options, numeric_res)
                {
                    return Some((*rule_set, t));
                }
            }
            RuleSet::SpecialChapter => {
                if let Some(t) = match_special_chapter(line, special_res) {
                    return Some((*rule_set, normalize_title(&t, options)));
                }
            }
            RuleSet::WeakTitle => {
                if let Some(t) = match_weak_title(line, prev_blank, next_blank, options) {
                    return Some((*rule_set, normalize_title(&t, options)));
                }
            }
        }
    }

    None
}

fn normalize_two_line_title(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let t = t.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, ':' | '：' | '、' | '.' | '．' | '-' | '—' | '~' | '～')
    });
    let t = t.trim();
    if t.is_empty() {
        return None;
    }
    Some(t.to_string())
}

fn normalize_title(title: &str, options: &ParseOptions) -> String {
    if !options.normalize_titles {
        return title.trim().to_string();
    }

    let mut t = title.trim().to_string();
    loop {
        let trimmed = t
            .trim_matches(|c: char| matches!(c, '【' | '】' | '《' | '》' | '(' | ')' | '（' | '）' | '[' | ']'))
            .trim()
            .to_string();
        if trimmed == t {
            break;
        }
        t = trimmed;
    }

    let mut out = String::with_capacity(t.len());
    let mut prev_space = false;
    for ch in t.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    let out = out.trim().to_string();

    if let Some(rest) = out.strip_prefix('第') {
        let mut digits = String::new();
        for c in rest.chars() {
            if c.is_ascii_digit() {
                digits.push(c);
            } else {
                break;
            }
        }
        if !digits.is_empty() && rest[digits.len()..].starts_with('章') {
            if let Ok(n) = digits.parse::<u32>() {
                let tail = rest[digits.len() + "章".len()..].trim();
                if tail.is_empty() {
                    return format!("第{}章", n);
                }
                return format!("第{}章 {}", n, tail);
            }
        }
    }

    out
}

fn detect_two_line_numeric_candidate(
    line: &str,
    next_line: &str,
    options: &ParseOptions,
    strict_res: &[Regex],
    numeric_res: &[Regex],
    special_res: &[Regex],
) -> Option<(String, String)> {
    if !is_enabled(RuleSet::NumericChapter, &options.enabled_rule_sets) {
        return None;
    }
    let a = line.trim();
    if a.is_empty() || a.len() > 5 || !a.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }

    let next_title = normalize_two_line_title(next_line)?;
    if next_title.chars().count() > options.two_line_title_max_len {
        return None;
    }
    if is_sentence_like(&next_title) {
        return None;
    }
    if match_chapter_title(next_line, false, false, options, strict_res, numeric_res, special_res)
        .is_some()
    {
        return None;
    }

    Some((normalize_title(&format!("第{}章 {}", a, next_title), options), next_title))
}

fn try_merge_two_line_header(
    base: &(RuleSet, String),
    next_line: &str,
    options: &ParseOptions,
    strict_res: &[Regex],
    numeric_res: &[Regex],
    special_res: &[Regex],
) -> Option<String> {
    let (_, base_title) = base;
    if base_title.contains(' ') {
        return None;
    }
    let next_title = normalize_two_line_title(next_line)?;
    if next_title.chars().count() > options.two_line_title_max_len {
        return None;
    }
    if is_sentence_like(&next_title) {
        return None;
    }
    if match_chapter_title(next_line, false, false, options, strict_res, numeric_res, special_res)
        .is_some()
    {
        return None;
    }
    Some(normalize_title(&format!("{} {}", base_title, next_title), options))
}

fn match_chapter_title_with_rule_and_merge(
    line: &str,
    next_line: &str,
    prev_blank: bool,
    next_blank: bool,
    options: &ParseOptions,
    strict_res: &[Regex],
    numeric_res: &[Regex],
    special_res: &[Regex],
) -> Option<(RuleSet, String, bool)> {
    let base = match_chapter_title_with_rule(
        line,
        prev_blank,
        next_blank,
        options,
        strict_res,
        numeric_res,
        special_res,
    );

    let base = base?;

    let can_merge = match base.0 {
        RuleSet::StrictChapter | RuleSet::NumericChapter => true,
        _ => false,
    };

    if can_merge {
        if let Some(merged) =
            try_merge_two_line_header(&base, next_line, options, strict_res, numeric_res, special_res)
        {
            return Some((base.0, merged, true));
        }
    }

    Some((base.0, base.1, false))
}

pub fn parse_outline_from_path<F>(
    path: impl AsRef<Path>,
    options: &ParseOptions,
    mut on_progress: F,
) -> Result<NovelOutline, String>
where
    F: FnMut(ProgressEvent),
{
    if options.enable_post_validate {
        return parse_outline_from_path_validated(path, options, on_progress);
    }

    let path = path.as_ref();
    on_progress(ProgressEvent::Started);

    let enc = sniff_encoding(path).map_err(|e| e.to_string())?;
    let encoding_name = enc.name().to_string();

    let vol_res = compile_patterns(&options.volume_patterns).map_err(|e| e.to_string())?;
    let strict_res = compile_patterns(&options.chapter_patterns).map_err(|e| e.to_string())?;
    let numeric_res =
        compile_patterns(&options.numeric_chapter_patterns).map_err(|e| e.to_string())?;
    let special_res =
        compile_patterns(&options.special_chapter_patterns).map_err(|e| e.to_string())?;

    let mut allow_two_line_numeric = options.two_line_numeric_min_occurrences <= 1;
    if !allow_two_line_numeric
        && is_enabled(RuleSet::NumericChapter, &options.enabled_rule_sets)
        && options.two_line_numeric_min_occurrences > 1
    {
        let mut count: u32 = 0;
        let mut scan_reader = open_decoded_reader(path, enc).map_err(|e| e.to_string())?;
        let mut buf_a = String::new();
        let mut buf_b = String::new();
        let mut has_a = scan_reader
            .read_line(&mut buf_a)
            .map_err(|e| e.to_string())?
            > 0;
        let mut has_b = scan_reader
            .read_line(&mut buf_b)
            .map_err(|e| e.to_string())?
            > 0;
        let mut line_no: u64 = 0;
        while has_a && line_no < 20000 {
            line_no += 1;
            let a = buf_a.trim_end_matches(['\r', '\n']);
            let b = if has_b {
                buf_b.trim_end_matches(['\r', '\n'])
            } else {
                ""
            };
            if detect_two_line_numeric_candidate(a, b, options, &strict_res, &numeric_res, &special_res)
                .is_some()
            {
                count += 1;
                if count >= options.two_line_numeric_min_occurrences {
                    allow_two_line_numeric = true;
                    break;
                }
            }
            buf_a.clear();
            std::mem::swap(&mut buf_a, &mut buf_b);
            buf_b.clear();
            has_a = has_b;
            has_b = scan_reader
                .read_line(&mut buf_b)
                .map_err(|e| e.to_string())?
                > 0;
        }
    }

    let mut reader = open_decoded_reader(path, enc).map_err(|e| e.to_string())?;

    let mut total_lines: u64 = 0;
    let mut current_volume = normalize_title(&options.default_volume, options);
    let mut volumes: Vec<VolumeMeta> = vec![VolumeMeta {
        title: current_volume.clone(),
        order: 1,
    }];

    let mut chapters: Vec<ChapterMeta> = Vec::new();

    let mut current_chapter_title: Option<String> = None;
    let mut current_chapter_start: u64 = 1;
    let mut current_preview = String::new();
    let mut preface_preview = String::new();
    let mut preface_finalized = false;
    let mut skip_header_match_line: u64 = 0;

    let mut prev_line = String::new();
    let mut curr_buf = String::new();
    let mut next_buf = String::new();

    let mut has_curr = reader
        .read_line(&mut curr_buf)
        .map_err(|e| e.to_string())?
        > 0;
    if !has_curr {
        on_progress(ProgressEvent::Done {
            chapters: 0,
            lines: 0,
        });
        return Ok(NovelOutline {
            encoding: encoding_name,
            chapters,
            volumes,
            total_lines: 0,
        });
    }

    let mut has_next = reader
        .read_line(&mut next_buf)
        .map_err(|e| e.to_string())?
        > 0;

    while has_curr {
        total_lines += 1;
        let line = curr_buf.trim_end_matches(['\r', '\n']);
        let prev_blank = prev_line.trim().is_empty();
        let next_blank = if has_next {
            next_buf.trim().is_empty()
        } else {
            true
        };

        let mut matched_volume: Option<String> = None;
        if line.chars().count() <= options.max_header_chars {
            for re in &vol_res {
                if let Some(cap) = re.captures(line) {
                    let a = cap.get(1).map(|m| m.as_str()).unwrap_or("").trim();
                    let b = cap.get(2).map(|m| m.as_str()).unwrap_or("").trim();
                    let base = if b.is_empty() {
                        format!("第{}卷", a)
                    } else {
                        format!("第{}卷 {}", a, b)
                    };
                    let mut title = base;
                    if b.is_empty() && has_next {
                        let next_line = next_buf.trim_end_matches(['\r', '\n']);
                        if let Some(next_title) = normalize_two_line_title(next_line) {
                            if next_title.chars().count() <= options.two_line_title_max_len
                                && !is_sentence_like(&next_title)
                                && !vol_res.iter().any(|r| r.is_match(next_line))
                            {
                                title = format!("{} {}", title, next_title);
                                skip_header_match_line = total_lines + 1;
                            }
                        }
                    }
                    matched_volume = Some(normalize_title(&title, options));
                    break;
                }
            }
        }

        if let Some(vtitle) = matched_volume {
            if let Some(prev_title) = current_chapter_title.take() {
                let end_line = total_lines.saturating_sub(1);
                if end_line >= current_chapter_start {
                    chapters.push(ChapterMeta {
                        order: chapters.len() as u32 + 1,
                        volume: current_volume.clone(),
                        title: normalize_title(&prev_title, options),
                        start_line: current_chapter_start,
                        end_line,
                        preview: current_preview.clone(),
                    });
                }
                current_preview.clear();
            } else if !preface_finalized {
                take_preview(&mut preface_preview, line, options.preview_chars);
            }

            current_volume = vtitle.clone();
            if !volumes.iter().any(|v| v.title == current_volume) {
                volumes.push(VolumeMeta {
                    title: current_volume.clone(),
                    order: volumes.len() as u32 + 1,
                });
            }
            on_progress(ProgressEvent::VolumeFound {
                title: current_volume.clone(),
                line: total_lines,
            });
            prev_line = line.to_string();
            curr_buf.clear();
            std::mem::swap(&mut curr_buf, &mut next_buf);
            next_buf.clear();
            has_curr = has_next;
            has_next = reader
                .read_line(&mut next_buf)
                .map_err(|e| e.to_string())?
                > 0;
            continue;
        }

        let matched = if total_lines == skip_header_match_line {
            skip_header_match_line = 0;
            None
        } else {
            let next_line = next_buf.trim_end_matches(['\r', '\n']);
            match_chapter_title_with_rule_and_merge(
                line,
                next_line,
                prev_blank,
                next_blank,
                options,
                &strict_res,
                &numeric_res,
                &special_res,
            )
            .map(|(_, t, merged)| (t, merged))
            .or_else(|| {
                if !allow_two_line_numeric {
                    return None;
                }
                detect_two_line_numeric_candidate(
                    line,
                    next_line,
                    options,
                    &strict_res,
                    &numeric_res,
                    &special_res,
                )
                .map(|(t, _)| (t, true))
            })
        };

        if let Some((ctitle, merged)) = matched {
            if let Some(prev_title) = current_chapter_title.take() {
                let end_line = total_lines.saturating_sub(1);
                if end_line >= current_chapter_start {
                    chapters.push(ChapterMeta {
                        order: chapters.len() as u32 + 1,
                        volume: current_volume.clone(),
                        title: normalize_title(&prev_title, options),
                        start_line: current_chapter_start,
                        end_line,
                        preview: current_preview.clone(),
                    });
                }
            } else if options.include_preface_if_any && !preface_finalized {
                let end_line = total_lines.saturating_sub(1);
                if end_line >= 1 {
                    let pre = preface_preview.trim().to_string();
                    if !pre.is_empty() {
                        chapters.push(ChapterMeta {
                            order: chapters.len() as u32 + 1,
                            volume: normalize_title(&options.default_volume, options),
                            title: normalize_title(&options.preface_title, options),
                            start_line: 1,
                            end_line,
                            preview: pre,
                        });
                    }
                }
                preface_finalized = true;
            }

            current_chapter_title = Some(ctitle.clone());
            current_chapter_start = total_lines;
            current_preview.clear();
            on_progress(ProgressEvent::ChapterFound {
                title: normalize_title(&ctitle, options),
                line: total_lines,
            });
            if merged {
                skip_header_match_line = total_lines + 1;
            }
            prev_line = line.to_string();
            curr_buf.clear();
            std::mem::swap(&mut curr_buf, &mut next_buf);
            next_buf.clear();
            has_curr = has_next;
            has_next = reader
                .read_line(&mut next_buf)
                .map_err(|e| e.to_string())?
                > 0;
            continue;
        }

        if current_chapter_title.is_some() {
            take_preview(&mut current_preview, line, options.preview_chars);
        } else if !preface_finalized {
            take_preview(&mut preface_preview, line, options.preview_chars);
        }

        prev_line = line.to_string();
        curr_buf.clear();
        std::mem::swap(&mut curr_buf, &mut next_buf);
        next_buf.clear();
        has_curr = has_next;
        has_next = reader
            .read_line(&mut next_buf)
            .map_err(|e| e.to_string())?
            > 0;
    }

    if let Some(last_title) = current_chapter_title.take() {
        chapters.push(ChapterMeta {
            order: chapters.len() as u32 + 1,
            volume: current_volume.clone(),
            title: normalize_title(&last_title, options),
            start_line: current_chapter_start,
            end_line: total_lines,
            preview: current_preview.clone(),
        });
    }

    on_progress(ProgressEvent::Done {
        chapters: chapters.len() as u32,
        lines: total_lines,
    });

    Ok(NovelOutline {
        encoding: encoding_name,
        chapters,
        volumes,
        total_lines,
    })
}

fn extract_numeric_chapter_no(title: &str) -> Option<u32> {
    if !title.starts_with('第') {
        return None;
    }
    let rest = title.strip_prefix('第')?;
    let mut num = String::new();
    for ch in rest.chars() {
        if ch.is_ascii_digit() {
            num.push(ch);
        } else {
            break;
        }
    }
    if num.is_empty() {
        return None;
    }
    if !rest[num.len()..].starts_with('章') {
        return None;
    }
    num.parse::<u32>().ok()
}

fn filter_numeric_candidates(
    candidates: &[HeaderCandidate],
    options: &ParseOptions,
) -> Vec<bool> {
    let mut keep = vec![true; candidates.len()];
    let mut numeric_indices = Vec::new();
    let mut numeric_numbers = Vec::new();
    for (i, c) in candidates.iter().enumerate() {
        if c.rule_set == RuleSet::NumericChapter {
            if let Some(n) = extract_numeric_chapter_no(&c.title) {
                numeric_indices.push(i);
                numeric_numbers.push(n);
            }
        }
    }

    if numeric_indices.len() < options.numeric_validate_min_run as usize {
        return keep;
    }

    for &i in &numeric_indices {
        keep[i] = false;
    }

    let mut run_start = 0usize;
    for j in 1..numeric_indices.len() {
        let prev = numeric_numbers[j - 1];
        let curr = numeric_numbers[j];
        let ok = curr >= prev && curr - prev <= options.numeric_validate_max_step.max(1);
        if !ok {
            let run_len = j - run_start;
            if run_len >= options.numeric_validate_min_run as usize {
                for k in run_start..j {
                    keep[numeric_indices[k]] = true;
                }
            }
            run_start = j;
        }
    }
    let run_len = numeric_indices.len() - run_start;
    if run_len >= options.numeric_validate_min_run as usize {
        for k in run_start..numeric_indices.len() {
            keep[numeric_indices[k]] = true;
        }
    }

    keep
}

pub fn parse_outline_from_path_validated<F>(
    path: impl AsRef<Path>,
    options: &ParseOptions,
    mut on_progress: F,
) -> Result<NovelOutline, String>
where
    F: FnMut(ProgressEvent),
{
    let path = path.as_ref();
    on_progress(ProgressEvent::Started);

    let enc = sniff_encoding(path).map_err(|e| e.to_string())?;
    let encoding_name = enc.name().to_string();

    let vol_res = compile_patterns(&options.volume_patterns).map_err(|e| e.to_string())?;
    let strict_res = compile_patterns(&options.chapter_patterns).map_err(|e| e.to_string())?;
    let numeric_res =
        compile_patterns(&options.numeric_chapter_patterns).map_err(|e| e.to_string())?;
    let special_res =
        compile_patterns(&options.special_chapter_patterns).map_err(|e| e.to_string())?;

    let mut volume_marks: Vec<VolumeMark> = Vec::new();
    let mut current_volume = normalize_title(&options.default_volume, options);
    let mut volumes: Vec<VolumeMeta> = vec![VolumeMeta {
        title: current_volume.clone(),
        order: 1,
    }];

    let mut candidates: Vec<HeaderCandidate> = Vec::new();
    let mut total_lines: u64 = 0;
    let mut skip_header_match_line: u64 = 0;
    let mut pending_two_line_numeric: Vec<(u64, String, String)> = Vec::new();

    let mut reader = open_decoded_reader(path, enc).map_err(|e| e.to_string())?;
    let mut prev_line = String::new();
    let mut curr_buf = String::new();
    let mut next_buf = String::new();

    let mut has_curr = reader
        .read_line(&mut curr_buf)
        .map_err(|e| e.to_string())?
        > 0;
    if !has_curr {
        on_progress(ProgressEvent::Done {
            chapters: 0,
            lines: 0,
        });
        return Ok(NovelOutline {
            encoding: encoding_name,
            chapters: Vec::new(),
            volumes,
            total_lines: 0,
        });
    }

    let mut has_next = reader
        .read_line(&mut next_buf)
        .map_err(|e| e.to_string())?
        > 0;

    while has_curr {
        total_lines += 1;
        let line = curr_buf.trim_end_matches(['\r', '\n']);
        let prev_blank = prev_line.trim().is_empty();
        let next_blank = if has_next { next_buf.trim().is_empty() } else { true };

        let mut volume_hit = false;
        if line.chars().count() <= options.max_header_chars {
            for re in &vol_res {
                if let Some(cap) = re.captures(line) {
                    let a = cap.get(1).map(|m| m.as_str()).unwrap_or("").trim();
                    let b = cap.get(2).map(|m| m.as_str()).unwrap_or("").trim();
                    let base = if b.is_empty() {
                        format!("第{}卷", a)
                    } else {
                        format!("第{}卷 {}", a, b)
                    };
                    let mut title = base;
                    if b.is_empty() && has_next {
                        let next_line = next_buf.trim_end_matches(['\r', '\n']);
                        if let Some(next_title) = normalize_two_line_title(next_line) {
                            if next_title.chars().count() <= options.two_line_title_max_len
                                && !is_sentence_like(&next_title)
                                && !vol_res.iter().any(|r| r.is_match(next_line))
                            {
                                title = format!("{} {}", title, next_title);
                                skip_header_match_line = total_lines + 1;
                            }
                        }
                    }
                    current_volume = normalize_title(&title, options);
                    if !volumes.iter().any(|v| v.title == current_volume) {
                        volumes.push(VolumeMeta {
                            title: current_volume.clone(),
                            order: volumes.len() as u32 + 1,
                        });
                    }
                    volume_marks.push(VolumeMark {
                        title: current_volume.clone(),
                        line: total_lines,
                    });
                    volume_hit = true;
                    break;
                }
            }
        }

        if !volume_hit {
            if total_lines == skip_header_match_line {
                skip_header_match_line = 0;
            } else {
                let next_line = next_buf.trim_end_matches(['\r', '\n']);
                if let Some((merged, _)) = detect_two_line_numeric_candidate(
                    line,
                    next_line,
                    options,
                    &strict_res,
                    &numeric_res,
                    &special_res,
                ) {
                    pending_two_line_numeric.push((total_lines, current_volume.clone(), merged));
                }
                if let Some((rule_set, title, merged)) = match_chapter_title_with_rule_and_merge(
                    line,
                    next_line,
                    prev_blank,
                    next_blank,
                    options,
                    &strict_res,
                    &numeric_res,
                    &special_res,
                ) {
                    candidates.push(HeaderCandidate {
                        line: total_lines,
                        volume: current_volume.clone(),
                        title,
                        rule_set,
                    });
                    if merged {
                        skip_header_match_line = total_lines + 1;
                    }
                }
            }
        }

        prev_line = line.to_string();
        curr_buf.clear();
        std::mem::swap(&mut curr_buf, &mut next_buf);
        next_buf.clear();
        has_curr = has_next;
        has_next = reader
            .read_line(&mut next_buf)
            .map_err(|e| e.to_string())?
            > 0;
    }

    if pending_two_line_numeric.len() as u32 >= options.two_line_numeric_min_occurrences {
        for (line, volume, title) in pending_two_line_numeric {
            candidates.push(HeaderCandidate {
                line,
                volume,
                title,
                rule_set: RuleSet::NumericChapter,
            });
        }
    }

    let numeric_keep = filter_numeric_candidates(&candidates, options);
    let mut filtered: Vec<HeaderCandidate> = candidates
        .into_iter()
        .enumerate()
        .filter_map(|(i, c)| {
            if c.rule_set != RuleSet::NumericChapter {
                return Some(c);
            }
            numeric_keep.get(i).copied().unwrap_or(true).then_some(c)
        })
        .collect();
    filtered.sort_by_key(|c| c.line);
    filtered.dedup_by(|b, a| {
        let a_no = extract_numeric_chapter_no(&a.title);
        let b_no = extract_numeric_chapter_no(&b.title);
        if let (Some(na), Some(nb)) = (a_no, b_no) {
            if na == nb && b.line.saturating_sub(a.line) <= 3 {
                return true;
            }
        }
        false
    });

    let mut chapters: Vec<ChapterMeta> = Vec::new();
    let mut volume_lines = volume_marks.iter().map(|v| v.line).collect::<Vec<_>>();
    volume_lines.sort_unstable();
    let mut vol_idx: usize = 0;

    for (idx, c) in filtered.iter().enumerate() {
        let next_header_line = if idx + 1 < filtered.len() {
            filtered[idx + 1].line
        } else {
            total_lines.saturating_add(1)
        };

        while vol_idx < volume_lines.len() && volume_lines[vol_idx] <= c.line {
            vol_idx += 1;
        }
        let next_volume_line = if vol_idx < volume_lines.len() && volume_lines[vol_idx] < next_header_line
        {
            volume_lines[vol_idx]
        } else {
            next_header_line
        };

        let cut_line = next_header_line.min(next_volume_line);
        let end_line = cut_line.saturating_sub(1).min(total_lines);
        chapters.push(ChapterMeta {
            order: chapters.len() as u32 + 1,
            volume: c.volume.clone(),
            title: normalize_title(&c.title, options),
            start_line: c.line,
            end_line,
            preview: String::new(),
        });
    }

    let mut preface_end = 0u64;
    if options.include_preface_if_any {
        if let Some(first) = chapters.first() {
            if first.start_line > 1 {
                preface_end = first.start_line.saturating_sub(1);
            }
        } else if total_lines > 0 {
            preface_end = total_lines;
        }
    }

    let mut preface_preview = String::new();
    let mut preview_reader = open_decoded_reader(path, enc).map_err(|e| e.to_string())?;
    let mut line_no: u64 = 0;
    let mut buf = String::new();
    let mut ch_idx: usize = 0;
    while preview_reader.read_line(&mut buf).map_err(|e| e.to_string())? > 0 {
        line_no += 1;
        let line = buf.trim_end_matches(['\r', '\n']);

        if preface_end > 0 && line_no <= preface_end {
            take_preview(&mut preface_preview, line, options.preview_chars);
        }

        while ch_idx < chapters.len() && line_no > chapters[ch_idx].end_line {
            ch_idx += 1;
        }
        if ch_idx < chapters.len() {
            let ch = &mut chapters[ch_idx];
            if line_no >= ch.start_line && line_no <= ch.end_line {
                if line_no != ch.start_line {
                    take_preview(&mut ch.preview, line, options.preview_chars);
                }
            }
        }

        buf.clear();
    }

    if preface_end > 0 {
        let pre = preface_preview.trim().to_string();
        if !pre.is_empty() {
            let mut new_chapters = Vec::with_capacity(chapters.len() + 1);
            new_chapters.push(ChapterMeta {
                order: 1,
                volume: normalize_title(&options.default_volume, options),
                title: normalize_title(&options.preface_title, options),
                start_line: 1,
                end_line: preface_end,
                preview: pre,
            });
            for mut ch in chapters {
                ch.order += 1;
                new_chapters.push(ch);
            }
            chapters = new_chapters;
        }
    }

    for vm in &volume_marks {
        on_progress(ProgressEvent::VolumeFound {
            title: vm.title.clone(),
            line: vm.line,
        });
    }
    for ch in &chapters {
        on_progress(ProgressEvent::ChapterFound {
            title: ch.title.clone(),
            line: ch.start_line,
        });
    }
    on_progress(ProgressEvent::Done {
        chapters: chapters.len() as u32,
        lines: total_lines,
    });

    Ok(NovelOutline {
        encoding: encoding_name,
        chapters,
        volumes,
        total_lines,
    })
}

pub fn suggest_rule_sets_from_path(
    path: impl AsRef<Path>,
    options: &ParseOptions,
    sample_lines: u64,
) -> Result<RuleSetSuggestion, String> {
    let path = path.as_ref();
    let enc = sniff_encoding(path).map_err(|e| e.to_string())?;
    let encoding_name = enc.name().to_string();

    let vol_res = compile_patterns(&options.volume_patterns).map_err(|e| e.to_string())?;
    let strict_res = compile_patterns(&options.chapter_patterns).map_err(|e| e.to_string())?;
    let numeric_res =
        compile_patterns(&options.numeric_chapter_patterns).map_err(|e| e.to_string())?;
    let special_res =
        compile_patterns(&options.special_chapter_patterns).map_err(|e| e.to_string())?;

    let mut stats = vec![
        RuleSetStat {
            rule_set: RuleSet::StrictChapter,
            hits: 0,
        },
        RuleSetStat {
            rule_set: RuleSet::NumericChapter,
            hits: 0,
        },
        RuleSetStat {
            rule_set: RuleSet::SpecialChapter,
            hits: 0,
        },
        RuleSetStat {
            rule_set: RuleSet::WeakTitle,
            hits: 0,
        },
    ];

    let mut reader = open_decoded_reader(path, enc).map_err(|e| e.to_string())?;
    let mut prev_line = String::new();
    let mut curr_buf = String::new();
    let mut next_buf = String::new();

    let mut has_curr = reader
        .read_line(&mut curr_buf)
        .map_err(|e| e.to_string())?
        > 0;
    if !has_curr {
        return Ok(RuleSetSuggestion {
            recommended: vec![RuleSet::WeakTitle],
            stats,
            encoding: encoding_name,
        });
    }

    let mut has_next = reader
        .read_line(&mut next_buf)
        .map_err(|e| e.to_string())?
        > 0;

    let mut line_no: u64 = 0;
    let mut skip_line_no: u64 = 0;
    while has_curr {
        line_no += 1;
        if line_no > sample_lines {
            break;
        }

        if line_no == skip_line_no {
            skip_line_no = 0;
            let line = curr_buf.trim_end_matches(['\r', '\n']);
            prev_line = line.to_string();
            curr_buf.clear();
            std::mem::swap(&mut curr_buf, &mut next_buf);
            next_buf.clear();
            has_curr = has_next;
            has_next = reader
                .read_line(&mut next_buf)
                .map_err(|e| e.to_string())?
                > 0;
            continue;
        }

        let line = curr_buf.trim_end_matches(['\r', '\n']);
        let prev_blank = prev_line.trim().is_empty();
        let next_blank = if has_next {
            next_buf.trim().is_empty()
        } else {
            true
        };
        let next_line = if has_next {
            next_buf.trim_end_matches(['\r', '\n'])
        } else {
            ""
        };

        let mut is_volume = false;
        if line.chars().count() <= options.max_header_chars {
            for re in &vol_res {
                if let Some(cap) = re.captures(line) {
                    is_volume = true;
                    let b = cap.get(2).map(|m| m.as_str()).unwrap_or("").trim();
                    if b.is_empty() && has_next {
                        let next_title = normalize_two_line_title(next_line);
                        if let Some(nt) = next_title {
                            if nt.chars().count() <= options.two_line_title_max_len
                                && !is_sentence_like(&nt)
                                && !vol_res.iter().any(|r| r.is_match(next_line))
                                && match_chapter_title(
                                    next_line,
                                    false,
                                    false,
                                    options,
                                    &strict_res,
                                    &numeric_res,
                                    &special_res,
                                )
                                .is_none()
                            {
                                skip_line_no = line_no + 1;
                            }
                        }
                    }
                    break;
                }
            }
        }

        if !is_volume {
            accumulate_rule_stats(
                line,
                next_line,
                prev_blank,
                next_blank,
                options,
                &vol_res,
                &strict_res,
                &numeric_res,
                &special_res,
                &mut stats,
            );
            if match_chapter_title_with_rule_and_merge(
                line,
                next_line,
                prev_blank,
                next_blank,
                options,
                &strict_res,
                &numeric_res,
                &special_res,
            )
            .map(|(_, _, merged)| merged)
            .unwrap_or(false)
                || detect_two_line_numeric_candidate(
                    line,
                    next_line,
                    options,
                    &strict_res,
                    &numeric_res,
                    &special_res,
                )
                .is_some()
            {
                skip_line_no = line_no + 1;
            }
        }

        prev_line = line.to_string();
        curr_buf.clear();
        std::mem::swap(&mut curr_buf, &mut next_buf);
        next_buf.clear();
        has_curr = has_next;
        has_next = reader
            .read_line(&mut next_buf)
            .map_err(|e| e.to_string())?
            > 0;
    }

    let mut recommended = Vec::new();
    for s in &stats {
        if s.rule_set != RuleSet::WeakTitle && s.hits > 0 {
            recommended.push(s.rule_set);
        }
    }
    if recommended.is_empty() {
        if stats.iter().any(|s| s.hits > 0) {
            recommended.push(RuleSet::WeakTitle);
        } else {
            recommended.push(RuleSet::WeakTitle);
        }
    }

    Ok(RuleSetSuggestion {
        recommended,
        stats,
        encoding: encoding_name,
    })
}

fn accumulate_rule_stats(
    line: &str,
    next_line: &str,
    prev_blank: bool,
    next_blank: bool,
    options: &ParseOptions,
    vol_res: &[Regex],
    strict_res: &[Regex],
    numeric_res: &[Regex],
    special_res: &[Regex],
    stats: &mut [RuleSetStat],
) {
    let mut is_volume = false;
    if line.chars().count() <= options.max_header_chars {
        for re in vol_res {
            if re.is_match(line) {
                is_volume = true;
                break;
            }
        }
    }
    if is_volume {
        return;
    }

    let mut merged = false;
    if let Some((rule_set, _, m)) = match_chapter_title_with_rule_and_merge(
        line,
        next_line,
        prev_blank,
        next_blank,
        options,
        strict_res,
        numeric_res,
        special_res,
    ) {
        merged = m;
        if let Some(s) = stats.iter_mut().find(|s| s.rule_set == rule_set) {
            s.hits += 1;
        }
    }
    if !merged {
        if detect_two_line_numeric_candidate(
            line,
            next_line,
            options,
            strict_res,
            numeric_res,
            special_res,
        )
        .is_some()
        {
            merged = true;
            if let Some(s) = stats
                .iter_mut()
                .find(|s| s.rule_set == RuleSet::NumericChapter)
            {
                s.hits += 1;
            }
        }
    }
    if !merged {
        if match_weak_title(line, prev_blank, next_blank, options).is_some() {
            if let Some(s) = stats.iter_mut().find(|s| s.rule_set == RuleSet::WeakTitle) {
                s.hits += 1;
            }
        }
    }
}

fn calc_recommended(stats: &[RuleSetStat]) -> Vec<RuleSet> {
    let mut recommended = Vec::new();
    for s in stats {
        if s.rule_set != RuleSet::WeakTitle && s.hits > 0 {
            recommended.push(s.rule_set);
        }
    }
    if recommended.is_empty() {
        recommended.push(RuleSet::WeakTitle);
    }
    recommended
}

pub fn suggest_rule_sets_from_path_multi(
    path: impl AsRef<Path>,
    options: &ParseOptions,
    segments: u32,
    segment_bytes: usize,
    max_lines_per_segment: u64,
) -> Result<RuleSetSuggestion, String> {
    let path = path.as_ref();
    let enc = sniff_encoding(path).map_err(|e| e.to_string())?;
    let encoding_name = enc.name().to_string();

    let vol_res = compile_patterns(&options.volume_patterns).map_err(|e| e.to_string())?;
    let strict_res = compile_patterns(&options.chapter_patterns).map_err(|e| e.to_string())?;
    let numeric_res =
        compile_patterns(&options.numeric_chapter_patterns).map_err(|e| e.to_string())?;
    let special_res =
        compile_patterns(&options.special_chapter_patterns).map_err(|e| e.to_string())?;

    let mut stats = vec![
        RuleSetStat {
            rule_set: RuleSet::StrictChapter,
            hits: 0,
        },
        RuleSetStat {
            rule_set: RuleSet::NumericChapter,
            hits: 0,
        },
        RuleSetStat {
            rule_set: RuleSet::SpecialChapter,
            hits: 0,
        },
        RuleSetStat {
            rule_set: RuleSet::WeakTitle,
            hits: 0,
        },
    ];

    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let size = meta.len();
    if size == 0 {
        return Ok(RuleSetSuggestion {
            recommended: vec![RuleSet::WeakTitle],
            stats,
            encoding: encoding_name,
        });
    }

    let segments = segments.max(1).min(9);
    let seg_bytes = segment_bytes.max(8 * 1024);
    let mut starts = Vec::new();
    for i in 0..segments {
        if i == 0 {
            starts.push(0u64);
            continue;
        }
        let center = (size as u128 * i as u128 / segments as u128) as u64;
        let half = (seg_bytes / 2) as u64;
        let mut start = center.saturating_sub(half);
        if start > size.saturating_sub(1) {
            start = size.saturating_sub(1);
        }
        starts.push(start);
    }
    starts.sort_unstable();
    starts.dedup();

    for start in starts {
        let mut f = File::open(path).map_err(|e| e.to_string())?;
        use std::io::Seek;
        use std::io::SeekFrom;
        f.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;

        let mut buf = vec![0u8; seg_bytes];
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        buf.truncate(n);
        if buf.is_empty() {
            continue;
        }

        let (cow, _, _) = enc.decode(&buf);
        let mut text = cow.to_string();
        if start != 0 {
            if let Some(pos) = text.find('\n') {
                text = text[pos + 1..].to_string();
            } else {
                continue;
            }
        }

        let lines = text.lines().take(max_lines_per_segment as usize).collect::<Vec<_>>();
        if lines.is_empty() {
            continue;
        }
        let mut idx: usize = 0;
        while idx < lines.len() {
            let line = lines[idx].trim_end_matches('\r');
            let prev_blank = if idx == 0 {
                true
            } else {
                lines[idx - 1].trim().is_empty()
            };
            let next_blank = if idx + 1 >= lines.len() {
                true
            } else {
                lines[idx + 1].trim().is_empty()
            };
            let next_line = if idx + 1 < lines.len() {
                lines[idx + 1].trim_end_matches('\r')
            } else {
                ""
            };

            let mut is_volume = false;
            if line.chars().count() <= options.max_header_chars {
                for re in &vol_res {
                    if let Some(cap) = re.captures(line) {
                        is_volume = true;
                        let b = cap.get(2).map(|m| m.as_str()).unwrap_or("").trim();
                        if b.is_empty()
                            && idx + 1 < lines.len()
                            && normalize_two_line_title(next_line)
                                .map(|nt| {
                                    nt.chars().count() <= options.two_line_title_max_len
                                        && !is_sentence_like(&nt)
                                })
                                .unwrap_or(false)
                        {
                            idx += 2;
                            break;
                        }
                        idx += 1;
                        break;
                    }
                }
                if is_volume {
                    continue;
                }
            }

            accumulate_rule_stats(
                line,
                next_line,
                prev_blank,
                next_blank,
                options,
                &vol_res,
                &strict_res,
                &numeric_res,
                &special_res,
                &mut stats,
            );
            if match_chapter_title_with_rule_and_merge(
                line,
                next_line,
                prev_blank,
                next_blank,
                options,
                &strict_res,
                &numeric_res,
                &special_res,
            )
            .map(|(_, _, merged)| merged)
            .unwrap_or(false)
                || detect_two_line_numeric_candidate(
                    line,
                    next_line,
                    options,
                    &strict_res,
                    &numeric_res,
                    &special_res,
                )
                .is_some()
            {
                idx += 2;
            } else {
                idx += 1;
            }
        }
    }

    let recommended = calc_recommended(&stats);
    Ok(RuleSetSuggestion {
        recommended,
        stats,
        encoding: encoding_name,
    })
}

pub fn split_to_dir(
    path: impl AsRef<Path>,
    outline: &NovelOutline,
    out_dir: impl AsRef<Path>,
) -> Result<Vec<PathBuf>, String> {
    let path = path.as_ref();
    let out_dir = out_dir.as_ref();
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;

    let enc = Encoding::for_label(outline.encoding.as_bytes()).unwrap_or(encoding_rs::UTF_8);
    let mut reader = open_decoded_reader(path, enc).map_err(|e| e.to_string())?;

    let mut outputs: Vec<PathBuf> = Vec::with_capacity(outline.chapters.len());
    if outline.chapters.is_empty() {
        return Ok(outputs);
    }

    let mut idx: usize = 0;
    let mut current_file: Option<File> = None;
    let mut current_end: u64 = outline.chapters[0].end_line;

    let mut line_no: u64 = 0;
    let mut buf = String::new();

    while reader.read_line(&mut buf).map_err(|e| e.to_string())? > 0 {
        line_no += 1;

        while idx < outline.chapters.len() && line_no > outline.chapters[idx].end_line {
            current_file.take();
            idx += 1;
            if idx < outline.chapters.len() {
                current_end = outline.chapters[idx].end_line;
            }
        }

        if idx >= outline.chapters.len() {
            break;
        }

        let ch = &outline.chapters[idx];
        if line_no < ch.start_line || line_no > current_end {
            buf.clear();
            continue;
        }

        if current_file.is_none() && line_no == ch.start_line {
            let vol = sanitize_filename(&ch.volume);
            let title = sanitize_filename(&ch.title);
            let filename = format!("{:04}_{}_{}.txt", ch.order, vol, title);
            let full = out_dir.join(filename);
            let f = File::create(&full).map_err(|e| e.to_string())?;
            outputs.push(full);
            current_file = Some(f);
        }

        if let Some(f) = current_file.as_mut() {
            f.write_all(buf.as_bytes()).map_err(|e| e.to_string())?;
        }

        buf.clear();
    }

    Ok(outputs)
}

fn stat_line_counts(outline: &NovelOutline) -> (u64, u64, u64, u64) {
    let mut min = u64::MAX;
    let mut max = 0u64;
    let mut sum = 0u64;
    for ch in &outline.chapters {
        let n = ch.end_line.saturating_sub(ch.start_line).saturating_add(1);
        min = min.min(n);
        max = max.max(n);
        sum = sum.saturating_add(n);
    }
    let avg = if outline.chapters.is_empty() {
        0
    } else {
        sum / outline.chapters.len() as u64
    };
    (min, avg, max, sum)
}

fn count_title_types(outline: &NovelOutline) -> (u32, u32, u32) {
    let mut numeric_no_title = 0u32;
    let mut numeric_with_title = 0u32;
    let mut non_numeric = 0u32;

    for ch in &outline.chapters {
        if let Some(rest) = ch.title.strip_prefix('第') {
            let mut digits = String::new();
            for c in rest.chars() {
                if c.is_ascii_digit() {
                    digits.push(c);
                } else {
                    break;
                }
            }
            if !digits.is_empty() && rest[digits.len()..].starts_with('章') {
                let tail = rest[digits.len() + "章".len()..].trim();
                if tail.is_empty() {
                    numeric_no_title += 1;
                } else {
                    numeric_with_title += 1;
                }
                continue;
            }
        }
        non_numeric += 1;
    }

    (numeric_no_title, numeric_with_title, non_numeric)
}

fn detect_anomalies(outline: &NovelOutline, limit: usize) -> Vec<String> {
    let mut last: Option<u32> = None;
    let mut missing = Vec::new();
    let mut reverse = Vec::new();
    let mut counts: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();

    for (idx, ch) in outline.chapters.iter().enumerate() {
        let Some(n) = extract_numeric_chapter_no(&ch.title) else {
            continue;
        };
        *counts.entry(n).or_insert(0) += 1;
        if let Some(prev) = last {
            if n < prev {
                if reverse.len() < limit {
                    reverse.push(format!("倒序：第{}章 -> 第{}章（chapter_index={}）", prev, n, idx + 1));
                }
            } else if n > prev + 1 {
                if missing.len() < limit {
                    missing.push(format!(
                        "缺章：{}..{}（between 第{}章 and 第{}章）",
                        prev + 1,
                        n - 1,
                        prev,
                        n
                    ));
                }
            }
        }
        last = Some(n);
    }

    let mut dup = counts
        .into_iter()
        .filter(|(_, c)| *c > 1)
        .collect::<Vec<_>>();
    dup.sort_by_key(|x| x.0);
    let dup = dup
        .into_iter()
        .take(limit)
        .map(|(n, c)| format!("重复章节号：第{}章 x{}", n, c))
        .collect::<Vec<_>>();

    let mut out = Vec::new();
    out.extend(missing.into_iter().take(limit));
    out.extend(reverse.into_iter().take(limit.saturating_sub(out.len())));
    if out.len() < limit {
        out.extend(dup.into_iter().take(limit.saturating_sub(out.len())));
    }
    out
}

fn compute_health(
    chapters_validated: usize,
    chapters_raw: usize,
    dropped_total: u32,
    min_lines: u64,
    ms_validated: u128,
    title_types: (u32, u32, u32),
    anomalies: &[String],
) -> DiagnoseHealth {
    let mut score: i32 = 100;
    let mut rec = Vec::new();

    if chapters_validated == 0 {
        return DiagnoseHealth {
            score: 0,
            recommendations: vec![
                "未识别出章节：建议先运行预分析，确认规则集是否匹配；必要时开启 WeakTitle 或补充章节正则"
                    .to_string(),
            ],
        };
    }

    let dropped_ratio = if chapters_raw == 0 {
        0.0
    } else {
        dropped_total as f64 / chapters_raw as f64
    };
    if dropped_ratio >= 0.05 {
        score -= 30;
        rec.push("drop 比例较高：正文中可能存在大量“数字/列表”干扰，建议重点检查 dropped_samples，必要时提高 numeric_validate_min_run 或关闭 NumericChapter".to_string());
    } else if dropped_ratio >= 0.02 {
        score -= 15;
        rec.push("存在一定 drop：可抽样检查 dropped_samples，确认是否误删".to_string());
    }

    if min_lines <= 1 {
        score -= 10;
        rec.push("存在极短章节（1 行级别）：建议抽样确认是否有误切或正文里有大量短行".to_string());
    }

    let (no_title, with_title, non_numeric) = title_types;
    let numeric_total = no_title + with_title;
    let total = numeric_total + non_numeric;
    if total > 0 {
        let ratio = numeric_total as f64 / total as f64;
        if ratio >= 0.95 && dropped_ratio > 0.0 {
            score -= 10;
            rec.push("章节几乎全为数字章头且出现 drop：建议关注是否混入正文列表项，必要时提高 two_line_numeric_min_occurrences 或收紧 numeric_chapter_patterns".to_string());
        }
    }

    if ms_validated >= 8000 {
        rec.push("解析耗时较长：可考虑在前端先做预分析，只在用户确认后再全量解析".to_string());
    }

    if !anomalies.is_empty() {
        score -= 10;
        rec.push("章节编号存在缺章/倒序/重复：建议查看 anomalies，并抽样确认目录是否符合预期".to_string());
    }

    if rec.is_empty() {
        rec.push("解析健康度良好：建议保持当前默认配置".to_string());
    }

    DiagnoseHealth {
        score: score.clamp(0, 100) as u32,
        recommendations: rec,
    }
}

fn dropped_samples_text(
    path: &Path,
    encoding: &str,
    needed_lines: &[u64],
    limit_lines: u64,
) -> Result<std::collections::HashMap<u64, String>, String> {
    let enc = Encoding::for_label(encoding.as_bytes()).unwrap_or(encoding_rs::UTF_8);
    let mut reader = open_decoded_reader(path, enc).map_err(|e| e.to_string())?;
    let mut wanted = needed_lines.to_vec();
    wanted.sort_unstable();
    wanted.dedup();
    let mut idx = 0usize;
    let mut line_no = 0u64;
    let mut buf = String::new();
    let mut out: std::collections::HashMap<u64, String> = std::collections::HashMap::new();
    while reader.read_line(&mut buf).map_err(|e| e.to_string())? > 0 {
        line_no += 1;
        if line_no > limit_lines {
            break;
        }
        while idx < wanted.len() && wanted[idx] < line_no {
            idx += 1;
        }
        if idx < wanted.len() && wanted[idx] == line_no {
            out.insert(line_no, buf.trim_end_matches(['\r', '\n']).to_string());
            idx += 1;
            if idx >= wanted.len() {
                break;
            }
        }
        buf.clear();
    }
    Ok(out)
}

pub fn diagnose_path(
    path: impl AsRef<Path>,
    parse_options: &ParseOptions,
    diag_options: &DiagnoseOptions,
) -> Result<DiagnoseReport, String> {
    let path = path.as_ref();

    let t0 = std::time::Instant::now();
    let suggestion = suggest_rule_sets_from_path_multi(
        path,
        parse_options,
        diag_options.suggest_segments,
        diag_options.suggest_segment_bytes,
        diag_options.suggest_max_lines_per_segment,
    )?;
    let suggest_ms = t0.elapsed().as_millis();

    let mut raw_opt = parse_options.clone();
    raw_opt.enable_post_validate = false;
    let t1 = std::time::Instant::now();
    let raw = parse_outline_from_path(path, &raw_opt, |_| {})?;
    let raw_ms = t1.elapsed().as_millis();

    let mut validated_opt = parse_options.clone();
    validated_opt.enable_post_validate = true;
    let t2 = std::time::Instant::now();
    let validated = parse_outline_from_path(path, &validated_opt, |_| {})?;
    let validated_ms = t2.elapsed().as_millis();

    let mut raw_counts: std::collections::HashMap<(u64, String), u32> =
        std::collections::HashMap::new();
    for c in &raw.chapters {
        *raw_counts
            .entry((c.start_line, c.title.clone()))
            .or_insert(0) += 1;
    }
    for c in &validated.chapters {
        let k = (c.start_line, c.title.clone());
        if let Some(v) = raw_counts.get_mut(&k) {
            if *v > 0 {
                *v -= 1;
            }
        }
    }
    let mut dropped = raw_counts
        .into_iter()
        .filter(|(_, cnt)| *cnt > 0)
        .map(|((l, t), cnt)| (l, t, cnt))
        .collect::<Vec<_>>();
    dropped.sort_by_key(|x| x.0);
    let dropped_total: u32 = dropped.iter().map(|x| x.2).sum();
    let dropped_ratio = if raw.chapters.is_empty() {
        0.0
    } else {
        dropped_total as f64 / raw.chapters.len() as f64
    };

    let (min_lines, avg_lines, max_lines, sum_lines) = stat_line_counts(&validated);
    let title_types = count_title_types(&validated);
    let anomalies = detect_anomalies(&validated, diag_options.anomalies_limit);
    let health = compute_health(
        validated.chapters.len(),
        raw.chapters.len(),
        dropped_total,
        min_lines,
        validated_ms,
        title_types,
        &anomalies,
    );

    let dropped_samples = if dropped_total > 0 {
        let take = dropped.iter().take(diag_options.dropped_samples_limit).collect::<Vec<_>>();
        let needed = take.iter().map(|x| x.0).collect::<Vec<_>>();
        let text_map = dropped_samples_text(
            path,
            &validated.encoding,
            &needed,
            diag_options.max_scan_lines_for_dropped_text,
        )?;
        take.into_iter()
            .map(|(line, title, count)| DiagnoseDroppedSample {
                line: *line,
                count: *count,
                title: title.clone(),
                text: text_map.get(line).cloned().unwrap_or_default(),
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };

    Ok(DiagnoseReport {
        file: path.display().to_string(),
        encoding: validated.encoding.clone(),
        volumes: validated.volumes.len(),
        ms: DiagnoseMs {
            suggest: suggest_ms,
            raw_parse: raw_ms,
            validated_parse: validated_ms,
        },
        chapters: DiagnoseChapters {
            raw: raw.chapters.len(),
            validated: validated.chapters.len(),
            dropped: dropped_total,
            dropped_ratio,
        },
        title_types: DiagnoseTitleTypes {
            numeric_no_title: title_types.0,
            numeric_with_title: title_types.1,
            non_numeric: title_types.2,
        },
        chapter_lines: DiagnoseChapterLines {
            min: min_lines,
            avg: avg_lines,
            max: max_lines,
            sum: sum_lines,
        },
        suggested_rule_sets: suggestion
            .recommended
            .iter()
            .map(|r| format!("{:?}", r))
            .collect(),
        suggest_stats: suggestion.stats.clone(),
        dropped_samples,
        anomalies,
        health,
    })
}

pub fn diagnose_dir(
    dir: impl AsRef<Path>,
    parse_options: &ParseOptions,
    diag_options: &DiagnoseOptions,
) -> Result<Vec<DiagnoseReport>, String> {
    let dir = dir.as_ref();
    let mut files = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|e| e == "txt").unwrap_or(false))
        .collect::<Vec<_>>();
    files.sort();
    let mut out = Vec::new();
    for p in files {
        out.push(diagnose_path(&p, parse_options, diag_options)?);
    }
    Ok(out)
}
