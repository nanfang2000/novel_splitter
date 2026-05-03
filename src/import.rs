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

use crate::{parse_outline_from_path, ParseOptions};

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
        return Ok(md);
    }
    Ok(build_from_headings(items))
}

fn extract_from_html_string(html: &str) -> String {
    let doc = Html::parse_document(html);
    let sel_h1 = Selector::parse("h1").unwrap();
    let sel_h2 = Selector::parse("h2").unwrap();
    let sel_h3 = Selector::parse("h3").unwrap();
    let sel_p = Selector::parse("p").unwrap();

    let mut items: Vec<(u8, String, String)> = Vec::new();
    let mut cur_level: Option<u8> = None;
    let mut cur_title = String::new();
    let mut cur_body = String::new();

    let mut headings: Vec<(u8, String)> = Vec::new();
    for h in doc.select(&sel_h1) {
        headings.push((1, h.text().collect::<String>()));
    }
    for h in doc.select(&sel_h2) {
        headings.push((2, h.text().collect::<String>()));
    }
    for h in doc.select(&sel_h3) {
        headings.push((3, h.text().collect::<String>()));
    }

    if headings.is_empty() {
        let mut text = String::new();
        for p in doc.select(&sel_p) {
            let t = p.text().collect::<String>().trim().to_string();
            if !t.is_empty() {
                text.push_str(&t);
                text.push('\n');
            }
        }
        return text;
    }

    let mut nodes = Vec::new();
    for n in doc.tree.root().children() {
        nodes.push(n);
    }

    for p in doc.select(&sel_p) {
        let t = p.text().collect::<String>().trim().to_string();
        if !t.is_empty() {
            cur_body.push_str(&t);
            cur_body.push('\n');
        }
    }

    for (lvl, title) in headings {
        if let Some(l) = cur_level.take() {
            items.push((l, cur_title.trim().to_string(), cur_body.trim().to_string()));
            cur_body.clear();
        }
        cur_level = Some(lvl);
        cur_title = title;
    }

    if let Some(l) = cur_level.take() {
        items.push((l, cur_title.trim().to_string(), cur_body.trim().to_string()));
    }

    build_from_headings(items)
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
        return Ok(text);
    }
    Ok(build_from_headings(items))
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
            Ok(XEvent::Start(e)) => {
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

    let mut combined = String::new();
    for t in titles {
        if !t.trim().is_empty() {
            combined.push_str(&format!("第1卷 {}\n", t.trim()));
            break;
        }
    }

    for item in items {
        let name = if base.is_empty() {
            item.clone()
        } else {
            format!("{}/{}", base, item)
        };
        if let Ok(xhtml) = read_zip_file(&mut zip, &name) {
            let s = String::from_utf8_lossy(&xhtml).to_string();
            let t = extract_from_html_string(&s);
            if !t.trim().is_empty() {
                combined.push_str(&t);
                if !combined.ends_with('\n') {
                    combined.push('\n');
                }
            }
        }
    }

    Ok(combined)
}

fn extract_from_pdf(path: &Path) -> Result<String, String> {
    pdf_extract::extract_text(path).map_err(|e| e.to_string())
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
