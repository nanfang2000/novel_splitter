use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use novel_splitter::{parse_outline_from_path, suggest_rule_sets_from_path_multi, ParseOptions};

fn is_txt(p: &Path) -> bool {
    p.extension() == Some(OsStr::new("txt"))
}

fn ms(d: Duration) -> u128 {
    d.as_millis()
}

fn stat_line_counts(outline: &novel_splitter::NovelOutline) -> (u64, u64, u64, u64) {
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

fn count_title_types(outline: &novel_splitter::NovelOutline) -> (u32, u32, u32) {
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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let tests_dir = PathBuf::from("tests");
    let mut files = fs::read_dir(&tests_dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| is_txt(p))
        .collect::<Vec<_>>();
    files.sort();

    if files.is_empty() {
        println!("no txt found in tests/");
        return Ok(());
    }

    let mut total_raw = Duration::from_millis(0);
    let mut total_validated = Duration::from_millis(0);
    let mut total_suggest = Duration::from_millis(0);

    for p in files {
        let meta = fs::metadata(&p)?;
        let size_mb = meta.len() as f64 / (1024.0 * 1024.0);
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("<unknown>");

        let mut opt_raw = ParseOptions::default();
        opt_raw.enable_post_validate = false;
        let mut opt = ParseOptions::default();
        opt.enable_post_validate = true;

        let t_s0 = Instant::now();
        let _suggestion = suggest_rule_sets_from_path_multi(&p, &opt, 3, 256 * 1024, 2000)?;
        let dt_s = t_s0.elapsed();
        total_suggest += dt_s;

        let t0 = Instant::now();
        let outline_raw = parse_outline_from_path(&p, &opt_raw, |_| {})?;
        let dt_raw = t0.elapsed();
        total_raw += dt_raw;

        let t1 = Instant::now();
        let outline = parse_outline_from_path(&p, &opt, |_| {})?;
        let dt = t1.elapsed();
        total_validated += dt;

        let (min_lines, avg_lines, max_lines, sum_lines) = stat_line_counts(&outline);
        let (no_title, with_title, non_numeric) = count_title_types(&outline);
        let preface = outline
            .chapters
            .first()
            .map(|c| c.title == opt.preface_title)
            .unwrap_or(false);

        println!("file={}", name);
        println!("  size_mb={:.2}", size_mb);
        println!("  encoding={}", outline.encoding);
        println!("  volumes={}", outline.volumes.len());
        println!(
            "  chapters: raw={} validated={} dropped={}",
            outline_raw.chapters.len(),
            outline.chapters.len(),
            outline_raw.chapters.len().saturating_sub(outline.chapters.len())
        );
        println!("  preface={}", preface);
        println!(
            "  title_types: numeric_no_title={} numeric_with_title={} non_numeric={}",
            no_title, with_title, non_numeric
        );
        println!(
            "  chapter_lines: min={} avg={} max={} sum={}",
            min_lines, avg_lines, max_lines, sum_lines
        );
        println!(
            "  ms: suggest={} raw_parse={} validated_parse={}",
            ms(dt_s),
            ms(dt_raw),
            ms(dt)
        );
        println!();
    }

    println!(
        "total_ms: suggest={} raw_parse={} validated_parse={}",
        ms(total_suggest),
        ms(total_raw),
        ms(total_validated)
    );
    Ok(())
}
