use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use quick_xml::events::Event as XEvent;
use quick_xml::Reader;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::{diagnose_path, parse_outline_from_path, DiagnoseOptions, DiagnoseReport, ParseOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceFormat {
    Txt,
    Epub,
    Docx,
    Markdown,
    Html,
    Pdf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentDirImport {
    pub merged_path: PathBuf,
    pub outline: crate::NovelOutline,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentImport {
    pub merged_path: Option<PathBuf>,
    pub outline: crate::NovelOutline,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentImportWithDiagnose {
    pub merged_path: Option<PathBuf>,
    pub outline: crate::NovelOutline,
    pub diagnose: DiagnoseReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentDirImportWithDiagnose {
    pub merged_path: PathBuf,
    pub outline: crate::NovelOutline,
    pub diagnose: DiagnoseReport,
}

fn detect_format(path: &Path) -> SourceFormat {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "txt" => SourceFormat::Txt,
        "epub" => SourceFormat::Epub,
        "docx" => SourceFormat::Docx,
        "md" | "markdown" => SourceFormat::Markdown,
        "html" | "htm" | "xhtml" => SourceFormat::Html,
        "pdf" => SourceFormat::Pdf,
        _ => SourceFormat::Txt,
    }
}

fn extract_from_txt(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Ok(String::from_utf8_lossy(&bytes[3..]).to_string());
    }
    let (utf8, _, had_err) = encoding_rs::UTF_8.decode(&bytes);
    if !had_err {
        return Ok(utf8.to_string());
    }
    let (gbk, _, _) = encoding_rs::GBK.decode(&bytes);
    Ok(gbk.to_string())
}

fn natural_key(s: &str) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut is_num = false;
    for c in s.chars() {
        if c.is_ascii_digit() {
            if !is_num && !buf.is_empty() {
                out.push((false, buf.to_ascii_lowercase()));
                buf.clear();
            }
            is_num = true;
            buf.push(c);
        } else {
            if is_num && !buf.is_empty() {
                out.push((true, buf.trim_start_matches('0').to_string()));
                buf.clear();
            }
            is_num = false;
            buf.push(c);
        }
    }
    if !buf.is_empty() {
        if is_num {
            out.push((true, buf.trim_start_matches('0').to_string()));
        } else {
            out.push((false, buf.to_ascii_lowercase()));
        }
    }
    out
}

fn cmp_natural(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let ka = natural_key(a);
    let kb = natural_key(b);
    let n = ka.len().min(kb.len());
    for i in 0..n {
        let (na, sa) = &ka[i];
        let (nb, sb) = &kb[i];
        match (na, nb) {
            (true, true) => {
                let pa = sa.parse::<u64>().unwrap_or(0);
                let pb = sb.parse::<u64>().unwrap_or(0);
                let ord = pa.cmp(&pb);
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (false, false) => {
                let ord = sa.cmp(sb);
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
        }
    }
    ka.len().cmp(&kb.len())
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for ent in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let p = ent.map_err(|e| e.to_string())?.path();
        if p.is_dir() {
            collect_files(&p, out)?;
        } else if matches!(
            p.extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str(),
            "txt" | "epub" | "docx" | "md" | "markdown" | "html" | "htm" | "xhtml" | "pdf"
        ) {
            let name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if name == "manifest.txt" || name == "toc.txt" || name == "index.txt" {
                continue;
            }
            out.push(p);
        }
    }
    Ok(())
}

fn read_manifest(root: &Path) -> Result<Option<Vec<PathBuf>>, String> {
    let candidates = ["manifest.txt", "toc.txt", "index.txt"];
    let mut manifest_path = None;
    for n in candidates {
        let p = root.join(n);
        if p.is_file() {
            manifest_path = Some(p);
            break;
        }
    }
    let Some(p) = manifest_path else { return Ok(None) };
    let raw = extract_from_txt(&p)?;
    let mut out = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t.starts_with('#') || t.starts_with("//") {
            continue;
        }
        let rel = t.trim_start_matches("./");
        let fp = root.join(rel);
        if fp.is_file() {
            out.push(fp);
        }
    }
    if out.is_empty() {
        return Ok(None);
    }
    Ok(Some(out))
}

fn file_title(p: &Path) -> String {
    p.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("chapter")
        .replace('_', " ")
        .replace('-', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn dir_title(p: &Path) -> String {
    p.file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("卷")
        .replace('_', " ")
        .replace('-', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn extract_any(path: &Path) -> Result<String, String> {
    match detect_format(path) {
        SourceFormat::Txt => extract_from_txt(path).map(|t| strip_gutenberg_boilerplate(&t)),
        SourceFormat::Markdown => extract_from_markdown(path),
        SourceFormat::Html => extract_from_html(path),
        SourceFormat::Docx => extract_from_docx(path),
        SourceFormat::Epub => extract_from_epub(path),
        SourceFormat::Pdf => extract_from_pdf(path),
    }
}

fn dir_import_parse_options(options: &ParseOptions) -> ParseOptions {
    let mut po = options.clone();
    po.volume_patterns = vec![r"(?m)^\s*@@V\s*([0-9]{1,6})\s*(.*)\s*$".to_string()];
    po.numeric_chapter_patterns = vec![r"(?m)^\s*@@C\s*([0-9]{1,6})\s*(.+?)\s*$".to_string()];
    po.enabled_rule_sets = vec![crate::RuleSet::NumericChapter, crate::RuleSet::SpecialChapter];
    po.enable_post_validate = false;
    po
}

pub fn parse_outline_from_document_dir<F>(
    dir: impl AsRef<Path>,
    options: &ParseOptions,
    mut on_progress: F,
) -> Result<DocumentDirImport, String>
where
    F: FnMut(crate::ProgressEvent),
{
    let root = dir.as_ref();
    let mut files = Vec::new();
    collect_files(root, &mut files)?;
    let manifest = read_manifest(root)?;
    if let Some(mut m) = manifest {
        let mut rest = files;
        rest.sort_by(|a, b| {
            let ra = a.strip_prefix(root).ok();
            let rb = b.strip_prefix(root).ok();
            match (ra, rb) {
                (Some(ra), Some(rb)) => cmp_natural(
                    &ra.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"),
                    &rb.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"),
                ),
                _ => cmp_natural(&a.to_string_lossy(), &b.to_string_lossy()),
            }
        });
        let mut seen: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
        let mut ordered = Vec::new();
        for p in m.drain(..) {
            if seen.insert(p.clone()) {
                ordered.push(p);
            }
        }
        for p in rest {
            if seen.insert(p.clone()) {
                ordered.push(p);
            }
        }
        files = ordered;
    } else {
        files.sort_by(|a, b| {
            let ra = a.strip_prefix(root).ok();
            let rb = b.strip_prefix(root).ok();
            match (ra, rb) {
                (Some(ra), Some(rb)) => cmp_natural(
                    &ra.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"),
                    &rb.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"),
                ),
                _ => cmp_natural(&a.to_string_lossy(), &b.to_string_lossy()),
            }
        });
    }

    let mut vol_order: Vec<String> = Vec::new();
    let mut vol_map: std::collections::HashMap<String, Vec<PathBuf>> = std::collections::HashMap::new();
    for f in files {
        let rel = f.strip_prefix(root).unwrap_or(&f);
        let v = rel.parent().unwrap_or(Path::new(""));
        let vname = if v.as_os_str().is_empty() {
            options.default_volume.clone()
        } else {
            dir_title(v)
        };
        if !vol_map.contains_key(&vname) {
            vol_order.push(vname.clone());
        }
        vol_map.entry(vname).or_default().push(f);
    }

    let mut merged = String::new();
    let mut vol_idx = 0u32;
    let mut ch_idx = 0u32;
    for vname in vol_order {
        let Some(fs) = vol_map.remove(&vname) else { continue };
        vol_idx += 1;
        merged.push_str(&format!("@@V {} {}\n\n", vol_idx, vname));
        for f in fs {
            ch_idx += 1;
            let title = file_title(&f);
            merged.push_str(&format!("@@C {} {}\n", ch_idx, title));
            let body = extract_any(&f).unwrap_or_default();
            merged.push_str(&body);
            if !merged.ends_with('\n') {
                merged.push('\n');
            }
            merged.push('\n');
        }
    }

    let merged_path = write_temp_utf8(&merged)?;
    on_progress(crate::ProgressEvent::Started);

    let po = dir_import_parse_options(options);

    let mut outline = parse_outline_from_path(&merged_path, &po, on_progress)?;
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    for ch in &outline.chapters {
        used.insert(ch.volume.clone());
    }
    outline.volumes.retain(|v| used.contains(&v.title));
    Ok(DocumentDirImport { merged_path, outline })
}

fn write_temp_utf8(text: &str) -> Result<PathBuf, String> {
    let mut p = std::env::temp_dir();
    let n = format!(
        "novel_splitter_import_{}_{}.txt",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos()
    );
    p.push(n);
    fs::write(&p, text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(p)
}

fn strip_gutenberg_boilerplate(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut start = 0usize;
    if let Some(i) = lower.find("*** start of") {
        if lower[i..].contains("project gutenberg") && lower[i..].contains("ebook") {
            if let Some(nl) = text[i..].find('\n') {
                start = i + nl + 1;
            }
        }
    }
    let mut end = text.len();
    if let Some(i) = lower.find("*** end of") {
        if lower[i..].contains("project gutenberg") && lower[i..].contains("ebook") {
            end = end.min(i);
        }
    }
    if let Some(i) = lower.find("the full project gutenberg") {
        end = end.min(i);
    }
    if let Some(i) = lower.find("project gutenberg-tm license") {
        end = end.min(i);
    }

    let mut s = if start < end {
        &text[start..end]
    } else {
        text
    }
    .trim();

    while s.starts_with('\u{feff}') {
        s = s.trim_start_matches('\u{feff}').trim_start();
    }
    s.to_string()
}

fn build_synthetic_text(
    volumes: Vec<String>,
    chapters: Vec<String>,
    bodies: Vec<String>,
) -> String {
    let mut out = String::new();
    for v in volumes {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&v);
        out.push('\n');
    }
    for (idx, ch) in chapters.into_iter().enumerate() {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&ch);
        out.push('\n');
        if let Some(b) = bodies.get(idx) {
            out.push_str(b);
            if !b.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    out
}

fn build_from_headings(items: Vec<(u8, String, String)>) -> String {
    let mut vol_idx = 0u32;
    let mut ch_idx = 0u32;
    let mut volumes = Vec::new();
    let mut chapters = Vec::new();
    let mut bodies = Vec::new();

    for (lvl, title, body) in items {
        if title.trim().is_empty() {
            continue;
        }
        if lvl == 1 {
            vol_idx += 1;
            volumes.push(format!("第{}卷 {}", vol_idx, title.trim()));
            continue;
        }
        ch_idx += 1;
        chapters.push(format!("第{}章 {}", ch_idx, title.trim()));
        bodies.push(body);
    }

    build_synthetic_text(volumes, chapters, bodies)
}

fn extract_from_markdown(path: &Path) -> Result<String, String> {
    let md = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    let parser = Parser::new_ext(&md, opts);

    let mut items: Vec<(u8, String, String)> = Vec::new();
    let mut cur_level: Option<u8> = None;
    let mut cur_title = String::new();
    let mut cur_body = String::new();
    let mut in_heading = false;

    for ev in parser {
        match ev {
            Event::Start(Tag::Heading { level, .. }) => {
                if let Some(l) = cur_level.take() {
                    items.push((l, cur_title.trim().to_string(), cur_body.trim().to_string()));
                }
                cur_title.clear();
                cur_body.clear();
                in_heading = true;
                cur_level = Some(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                in_heading = false;
            }
            Event::Text(t) => {
                if in_heading {
                    cur_title.push_str(&t);
                } else {
                    cur_body.push_str(&t);
                    cur_body.push('\n');
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if !in_heading {
                    cur_body.push('\n');
                }
            }
            _ => {}
        }
    }
    if let Some(l) = cur_level.take() {
        items.push((l, cur_title.trim().to_string(), cur_body.trim().to_string()));
    }
    if items.is_empty() {
        return Ok(strip_gutenberg_boilerplate(&md));
    }
    Ok(strip_gutenberg_boilerplate(&build_from_headings(items)))
}

fn html_extract_items(html: &str) -> (Vec<(u8, String, String)>, String) {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("h1, h2, h3, p").unwrap();

    let mut items: Vec<(u8, String, String)> = Vec::new();
    let mut cur_level: Option<u8> = None;
    let mut cur_title = String::new();
    let mut cur_body = String::new();
    let mut plain = String::new();

    for el in doc.select(&sel) {
        let name = el.value().name();
        if name == "h1" || name == "h2" || name == "h3" {
            let title = el
                .text()
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let trimmed = title.trim();
            if name == "h2" || name == "h3" {
                if trimmed.starts_with('{') && trimmed.ends_with('}') && trimmed.len() <= 12 {
                    continue;
                }
                let lower = trimmed.to_ascii_lowercase();
                if lower.contains("project gutenberg")
                    || lower.contains("license")
                    || lower == "contents"
                    || lower.starts_with("by ")
                {
                    continue;
                }
                let mut ok = false;
                if lower.contains("chapter") {
                    ok = true;
                } else if trimmed.starts_with('第') && trimmed.contains('章') {
                    ok = true;
                } else if trimmed.len() <= 12 {
                    let t = trimmed
                        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '.' | '·' | '-' | '—' | '–' | ':' | '：'));
                    if !t.is_empty()
                        && t.chars().all(|c| c.is_ascii_digit() || matches!(c, 'I' | 'V' | 'X' | 'L' | 'C' | 'D' | 'M' | 'i' | 'v' | 'x' | 'l' | 'c' | 'd' | 'm'))
                    {
                        ok = true;
                    }
                }
                if !ok {
                    continue;
                }
            }
            if let Some(l) = cur_level.take() {
                items.push((l, cur_title.trim().to_string(), cur_body.trim().to_string()));
            }
            cur_title = title;
            cur_body.clear();
            cur_level = Some(match name {
                "h1" => 1,
                "h2" => 2,
                _ => 3,
            });
            continue;
        }

        if name == "p" {
            let t = el
                .text()
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !t.is_empty() {
                if cur_level.is_some() {
                    cur_body.push_str(&t);
                    cur_body.push('\n');
                } else {
                    plain.push_str(&t);
                    plain.push('\n');
                }
            }
        }
    }

    if let Some(l) = cur_level.take() {
        items.push((l, cur_title.trim().to_string(), cur_body.trim().to_string()));
    }

    (items, plain)
}

fn extract_from_html_string(html: &str) -> String {
    let (items, plain) = html_extract_items(html);
    if items.is_empty() {
        return strip_gutenberg_boilerplate(&plain);
    }
    strip_gutenberg_boilerplate(&build_from_headings(items))
}

fn extract_from_html(path: &Path) -> Result<String, String> {
    let html = fs::read_to_string(path).map_err(|e| e.to_string())?;
    Ok(extract_from_html_string(&html))
}

fn read_zip_file(zip: &mut ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Result<Vec<u8>, String> {
    let mut f = zip.by_name(name).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

fn docx_paragraphs(doc_xml: &[u8]) -> Result<Vec<(Option<u8>, String)>, String> {
    let mut reader = Reader::from_reader(Cursor::new(doc_xml));
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut in_p = false;
    let mut in_t = false;
    let mut text = String::new();
    let mut heading_level: Option<u8> = None;
    let mut out = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(XEvent::Start(e)) => {
                let n = e.name().as_ref().to_vec();
                if n.as_slice() == b"w:p" {
                    in_p = true;
                    text.clear();
                    heading_level = None;
                } else if in_p && n.as_slice() == b"w:t" {
                    in_t = true;
                } else if in_p && n.as_slice() == b"w:pStyle" {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"w:val" {
                            let v = a.unescape_value().map_err(|e| e.to_string())?;
                            let v = v.as_ref();
                            if v.starts_with("Heading") {
                                let n = v.trim_start_matches("Heading").parse::<u8>().ok();
                                heading_level = n;
                            }
                        }
                    }
                }
            }
            Ok(XEvent::Empty(e)) => {
                let n = e.name().as_ref().to_vec();
                if in_p && n.as_slice() == b"w:pStyle" {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"w:val" {
                            let v = a.unescape_value().map_err(|e| e.to_string())?;
                            let v = v.as_ref();
                            if v.starts_with("Heading") {
                                let n = v.trim_start_matches("Heading").parse::<u8>().ok();
                                heading_level = n;
                            }
                        }
                    }
                }
            }
            Ok(XEvent::End(e)) => {
                let n = e.name().as_ref().to_vec();
                if n.as_slice() == b"w:t" {
                    in_t = false;
                } else if n.as_slice() == b"w:p" {
                    in_p = false;
                    let t = text.trim().to_string();
                    if !t.is_empty() {
                        out.push((heading_level, t));
                    }
                }
            }
            Ok(XEvent::Text(e)) => {
                if in_t {
                    let t = e.unescape().map_err(|e| e.to_string())?;
                    text.push_str(&t);
                }
            }
            Ok(XEvent::Eof) => break,
            Err(e) => return Err(e.to_string()),
            _ => {}
        }
        buf.clear();
    }

    Ok(out)
}

fn extract_from_docx(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let doc_xml = read_zip_file(&mut zip, "word/document.xml")?;
    let paras = docx_paragraphs(&doc_xml)?;

    let mut items: Vec<(u8, String, String)> = Vec::new();
    let mut cur_level: Option<u8> = None;
    let mut cur_title = String::new();
    let mut cur_body = String::new();

    for (lvl_opt, t) in &paras {
        if let Some(lvl) = *lvl_opt {
            let lvl = lvl.min(6);
            if let Some(cl) = cur_level.take() {
                items.push((cl, cur_title.trim().to_string(), cur_body.trim().to_string()));
            }
            cur_title = t.clone();
            cur_body.clear();
            cur_level = Some(lvl);
        } else {
            cur_body.push_str(t);
            cur_body.push('\n');
        }
    }
    if let Some(cl) = cur_level.take() {
        items.push((cl, cur_title.trim().to_string(), cur_body.trim().to_string()));
    }

    if items.is_empty() {
        let mut text = String::new();
        for (_, t) in &paras {
            text.push_str(t);
            text.push('\n');
        }
        return Ok(strip_gutenberg_boilerplate(&text));
    }
    Ok(strip_gutenberg_boilerplate(&build_from_headings(items)))
}

fn html_to_plain(html: &str) -> String {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("p").unwrap();
    let mut out = String::new();
    for p in doc.select(&sel) {
        let t = p
            .text()
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if !t.is_empty() {
            out.push_str(&t);
            out.push('\n');
        }
    }
    out
}

fn zip_find_by_suffix(zip: &mut ZipArchive<Cursor<Vec<u8>>>, suffix: &str) -> Option<String> {
    for i in 0..zip.len() {
        if let Ok(f) = zip.by_index(i) {
            let name = f.name().to_string();
            if name.to_ascii_lowercase().ends_with(suffix) {
                return Some(name);
            }
        }
    }
    None
}

fn epub_parse_ncx(ncx_xml: &[u8]) -> Result<Vec<(u32, String, String)>, String> {
    let mut reader = Reader::from_reader(Cursor::new(ncx_xml));
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();

    let mut depth: u32 = 0;
    let mut in_text = false;
    let mut cur_title = String::new();
    let mut cur_src = String::new();
    let mut out = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(XEvent::Start(e)) => {
                let n = e.name().as_ref().to_vec();
                if n.ends_with(b"navPoint") {
                    depth += 1;
                    cur_title.clear();
                    cur_src.clear();
                } else if n.ends_with(b"text") {
                    in_text = true;
                } else if n.ends_with(b"content") {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref().ends_with(b"src") {
                            cur_src = a.unescape_value().map_err(|e| e.to_string())?.to_string();
                        }
                    }
                }
            }
            Ok(XEvent::Empty(e)) => {
                let n = e.name().as_ref().to_vec();
                if n.ends_with(b"content") {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref().ends_with(b"src") {
                            cur_src = a.unescape_value().map_err(|e| e.to_string())?.to_string();
                        }
                    }
                }
            }
            Ok(XEvent::End(e)) => {
                let n = e.name().as_ref().to_vec();
                if n.ends_with(b"text") {
                    in_text = false;
                } else if n.ends_with(b"navPoint") {
                    if !cur_title.trim().is_empty() && !cur_src.trim().is_empty() {
                        out.push((depth, cur_title.trim().to_string(), cur_src.trim().to_string()));
                    }
                    if depth > 0 {
                        depth -= 1;
                    }
                }
            }
            Ok(XEvent::Text(e)) => {
                if in_text {
                    let t = e.unescape().map_err(|e| e.to_string())?;
                    if !t.trim().is_empty() {
                        cur_title.push_str(&t);
                    }
                }
            }
            Ok(XEvent::Eof) => break,
            Err(e) => return Err(e.to_string()),
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

fn epub_parse_nav_html(nav_html: &str) -> Vec<(u32, String, String)> {
    let doc = Html::parse_document(nav_html);
    let sel = Selector::parse("nav a").unwrap();
    let mut out = Vec::new();
    for a in doc.select(&sel) {
        let href = a.value().attr("href").unwrap_or("").trim();
        let title = a
            .text()
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if href.is_empty() || title.is_empty() {
            continue;
        }
        out.push((1, title, href.to_string()));
    }
    out
}

fn epub_should_skip_toc(title: &str, href: &str) -> bool {
    let t = title.trim().to_ascii_lowercase();
    let h = href.trim().to_ascii_lowercase();
    let bad = [
        "cover",
        "titlepage",
        "title page",
        "imprint",
        "colophon",
        "uncopyright",
        "copyright",
        "contents",
        "license",
        "edition",
        "fulcrum",
        "about",
        "notes",
    ];
    bad.iter().any(|b| t == *b || t.contains(b) || h.contains(b))
}

fn epub_rootfile(container_xml: &[u8]) -> Result<String, String> {
    let mut reader = Reader::from_reader(Cursor::new(container_xml));
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(XEvent::Empty(e)) | Ok(XEvent::Start(e)) => {
                if e.name().as_ref().ends_with(b"rootfile") {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref().ends_with(b"full-path") {
                            let v = a.unescape_value().map_err(|e| e.to_string())?;
                            return Ok(v.to_string());
                        }
                    }
                }
            }
            Ok(XEvent::Eof) => break,
            Err(e) => return Err(e.to_string()),
            _ => {}
        }
        buf.clear();
    }
    Err("epub container.xml missing rootfile".to_string())
}

fn epub_spine_items(opf_xml: &[u8]) -> Result<(Vec<String>, Vec<String>), String> {
    let mut reader = Reader::from_reader(Cursor::new(opf_xml));
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();

    let mut manifest: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut spine: Vec<String> = Vec::new();
    let mut titles: Vec<String> = Vec::new();
    let mut in_title = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(XEvent::Start(e)) | Ok(XEvent::Empty(e)) => {
                let n = e.name().as_ref().to_vec();
                if n.ends_with(b"title") {
                    in_title = true;
                }
                if n.ends_with(b"item") {
                    let mut id = None;
                    let mut href = None;
                    for a in e.attributes().flatten() {
                        let k = a.key.as_ref();
                        if k.ends_with(b"id") {
                            id = Some(a.unescape_value().map_err(|e| e.to_string())?.to_string());
                        } else if k.ends_with(b"href") {
                            href = Some(a.unescape_value().map_err(|e| e.to_string())?.to_string());
                        }
                    }
                    if let (Some(id), Some(href)) = (id, href) {
                        manifest.insert(id, href);
                    }
                }
                if n.ends_with(b"itemref") {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref().ends_with(b"idref") {
                            spine.push(a.unescape_value().map_err(|e| e.to_string())?.to_string());
                        }
                    }
                }
            }
            Ok(XEvent::End(e)) => {
                let n = e.name().as_ref().to_vec();
                if n.ends_with(b"title") {
                    in_title = false;
                }
            }
            Ok(XEvent::Text(e)) => {
                if in_title {
                    let t = e.unescape().map_err(|e| e.to_string())?.to_string();
                    if !t.trim().is_empty() {
                        titles.push(t);
                    }
                }
            }
            Ok(XEvent::Eof) => break,
            Err(e) => return Err(e.to_string()),
            _ => {}
        }
        buf.clear();
    }

    let mut out = Vec::new();
    for id in spine {
        if let Some(href) = manifest.get(&id) {
            out.push(href.clone());
        }
    }
    Ok((out, titles))
}

fn extract_from_epub(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let container_xml = read_zip_file(&mut zip, "META-INF/container.xml")?;
    let root = epub_rootfile(&container_xml)?;
    let opf = read_zip_file(&mut zip, &root)?;
    let (items, titles) = epub_spine_items(&opf)?;

    let base = Path::new(&root)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    let mut toc: Vec<(u32, String, String)> = Vec::new();
    if let Some(ncx_name) = zip_find_by_suffix(&mut zip, "toc.ncx") {
        if let Ok(ncx) = read_zip_file(&mut zip, &ncx_name) {
            toc = epub_parse_ncx(&ncx)?;
        }
    }
    if toc.is_empty() {
        if let Some(nav_name) = zip_find_by_suffix(&mut zip, "nav.xhtml") {
            if let Ok(nav) = read_zip_file(&mut zip, &nav_name) {
                toc = epub_parse_nav_html(&String::from_utf8_lossy(&nav));
            }
        }
    }

    let volume_title = titles
        .into_iter()
        .find(|t| !t.trim().is_empty())
        .unwrap_or_default();

    if !toc.is_empty() {
        let has_nested = toc.iter().any(|(d, _, _)| *d >= 2);
        let mut out_items: Vec<(u8, String, String)> = Vec::new();
        if !volume_title.trim().is_empty() {
            out_items.push((1, volume_title.trim().to_string(), String::new()));
        }
        let plain = String::new();

        for (depth, title, src) in toc {
            if epub_should_skip_toc(&title, &src) {
                continue;
            }
            let src = src.split('#').next().unwrap_or("").to_string();
            if src.is_empty() {
                continue;
            }
            let lvl = if has_nested {
                if depth <= 1 { 1 } else { 2 }
            } else {
                2
            };
            if lvl == 1 {
                out_items.push((1, title, String::new()));
                continue;
            }

            let name = if base.is_empty() {
                src.clone()
            } else {
                format!("{}/{}", base, src)
            };
            if let Ok(xhtml) = read_zip_file(&mut zip, &name) {
                let s = String::from_utf8_lossy(&xhtml).to_string();
                let body = html_to_plain(&s);
                out_items.push((2, title, body));
            }
        }

        let mut combined = if out_items.is_empty() {
            plain
        } else {
            let mut t = build_from_headings(out_items);
            if !plain.trim().is_empty() {
                if !t.ends_with('\n') {
                    t.push('\n');
                }
                t.push_str(&plain);
            }
            t
        };
        if !combined.ends_with('\n') {
            combined.push('\n');
        }
        return Ok(strip_gutenberg_boilerplate(&combined));
    }

    let mut all_items: Vec<(u8, String, String)> = Vec::new();
    if !volume_title.trim().is_empty() {
        all_items.push((1, volume_title.trim().to_string(), String::new()));
    }
    let mut plain = String::new();

    for item in items {
        let name = if base.is_empty() {
            item.clone()
        } else {
            format!("{}/{}", base, item)
        };
        if let Ok(xhtml) = read_zip_file(&mut zip, &name) {
            let s = String::from_utf8_lossy(&xhtml).to_string();
            let (mut its, p) = html_extract_items(&s);
            for (lvl, title, body) in its.drain(..) {
                let lvl = if lvl == 1 { 2 } else { lvl };
                all_items.push((lvl, title, body));
            }
            if !p.trim().is_empty() {
                plain.push_str(&p);
                if !plain.ends_with('\n') {
                    plain.push('\n');
                }
            }
        }
    }

    let mut combined = if all_items.is_empty() {
        plain
    } else {
        let mut t = build_from_headings(all_items);
        if !plain.trim().is_empty() {
            if !t.ends_with('\n') {
                t.push('\n');
            }
            t.push_str(&plain);
        }
        t
    };
    if !combined.ends_with('\n') {
        combined.push('\n');
    }
    Ok(strip_gutenberg_boilerplate(&combined))
}

fn extract_from_pdf(path: &Path) -> Result<String, String> {
    pdf_extract::extract_text(path)
        .map_err(|e| e.to_string())
        .map(|t| strip_gutenberg_boilerplate(&t))
}

pub fn parse_outline_from_document_path<F>(
    path: impl AsRef<Path>,
    options: &ParseOptions,
    on_progress: F,
) -> Result<crate::NovelOutline, String>
where
    F: FnMut(crate::ProgressEvent),
{
    let path = path.as_ref();
    match detect_format(path) {
        SourceFormat::Txt => parse_outline_from_path(path, options, on_progress),
        SourceFormat::Markdown => {
            let text = extract_from_markdown(path)?;
            let tmp = write_temp_utf8(&text)?;
            let res = parse_outline_from_path(&tmp, options, on_progress);
            let _ = fs::remove_file(&tmp);
            res
        }
        SourceFormat::Html => {
            let text = extract_from_html(path)?;
            let tmp = write_temp_utf8(&text)?;
            let res = parse_outline_from_path(&tmp, options, on_progress);
            let _ = fs::remove_file(&tmp);
            res
        }
        SourceFormat::Docx => {
            let text = extract_from_docx(path)?;
            let tmp = write_temp_utf8(&text)?;
            let res = parse_outline_from_path(&tmp, options, on_progress);
            let _ = fs::remove_file(&tmp);
            res
        }
        SourceFormat::Epub => {
            let text = extract_from_epub(path)?;
            let tmp = write_temp_utf8(&text)?;
            let res = parse_outline_from_path(&tmp, options, on_progress);
            let _ = fs::remove_file(&tmp);
            res
        }
        SourceFormat::Pdf => {
            let text = extract_from_pdf(path)?;
            let tmp = write_temp_utf8(&text)?;
            let res = parse_outline_from_path(&tmp, options, on_progress);
            let _ = fs::remove_file(&tmp);
            res
        }
    }
}

pub fn import_document<F>(
    path: impl AsRef<Path>,
    options: &ParseOptions,
    on_progress: F,
) -> Result<DocumentImport, String>
where
    F: FnMut(crate::ProgressEvent),
{
    let path = path.as_ref();
    match detect_format(path) {
        SourceFormat::Txt => Ok(DocumentImport {
            merged_path: None,
            outline: parse_outline_from_path(path, options, on_progress)?,
        }),
        SourceFormat::Markdown => {
            let text = extract_from_markdown(path)?;
            let tmp = write_temp_utf8(&text)?;
            let outline = parse_outline_from_path(&tmp, options, on_progress)?;
            Ok(DocumentImport {
                merged_path: Some(tmp),
                outline,
            })
        }
        SourceFormat::Html => {
            let text = extract_from_html(path)?;
            let tmp = write_temp_utf8(&text)?;
            let outline = parse_outline_from_path(&tmp, options, on_progress)?;
            Ok(DocumentImport {
                merged_path: Some(tmp),
                outline,
            })
        }
        SourceFormat::Docx => {
            let text = extract_from_docx(path)?;
            let tmp = write_temp_utf8(&text)?;
            let outline = parse_outline_from_path(&tmp, options, on_progress)?;
            Ok(DocumentImport {
                merged_path: Some(tmp),
                outline,
            })
        }
        SourceFormat::Epub => {
            let text = extract_from_epub(path)?;
            let tmp = write_temp_utf8(&text)?;
            let outline = parse_outline_from_path(&tmp, options, on_progress)?;
            Ok(DocumentImport {
                merged_path: Some(tmp),
                outline,
            })
        }
        SourceFormat::Pdf => {
            let text = extract_from_pdf(path)?;
            let tmp = write_temp_utf8(&text)?;
            let outline = parse_outline_from_path(&tmp, options, on_progress)?;
            Ok(DocumentImport {
                merged_path: Some(tmp),
                outline,
            })
        }
    }
}

pub fn import_document_with_diagnose<F>(
    path: impl AsRef<Path>,
    options: &ParseOptions,
    diag_options: &DiagnoseOptions,
    mut on_progress: F,
) -> Result<DocumentImportWithDiagnose, String>
where
    F: FnMut(crate::ProgressEvent),
{
    let path = path.as_ref();
    let imported = import_document(path, options, &mut on_progress)?;
    let diagnose_target = imported.merged_path.as_deref().unwrap_or(path);
    let diagnose = diagnose_path(diagnose_target, options, diag_options)?;
    Ok(DocumentImportWithDiagnose {
        merged_path: imported.merged_path,
        outline: imported.outline,
        diagnose,
    })
}

pub fn import_document_dir_with_diagnose<F>(
    dir: impl AsRef<Path>,
    options: &ParseOptions,
    diag_options: &DiagnoseOptions,
    on_progress: F,
) -> Result<DocumentDirImportWithDiagnose, String>
where
    F: FnMut(crate::ProgressEvent),
{
    let imported = parse_outline_from_document_dir(dir, options, on_progress)?;
    let po = dir_import_parse_options(options);
    let diagnose = diagnose_path(&imported.merged_path, &po, diag_options)?;
    Ok(DocumentDirImportWithDiagnose {
        merged_path: imported.merged_path,
        outline: imported.outline,
        diagnose,
    })
}

#[cfg(test)]
mod tests {
    use super::strip_gutenberg_boilerplate;

    #[test]
    fn strip_gutenberg_markers() {
        let s = concat!(
            "header\n",
            "*** START OF THIS PROJECT GUTENBERG EBOOK TEST ***\n",
            "line1\n",
            "line2\n",
            "THE FULL PROJECT GUTENBERG LICENSE\n",
            "license\n",
            "*** END OF THIS PROJECT GUTENBERG EBOOK TEST ***\n",
            "tail\n",
        );
        let out = strip_gutenberg_boilerplate(s);
        assert_eq!(out, "line1\nline2");
    }
}
