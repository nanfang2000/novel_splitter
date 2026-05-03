use std::{
    collections::HashMap,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

use novel_splitter::{parse_outline_from_path, ParseOptions};

fn is_txt(p: &Path) -> bool {
    p.extension() == Some(OsStr::new("txt"))
}

fn load_lines(path: &Path, encoding: &str) -> Vec<String> {
    let bytes = fs::read(path).unwrap_or_default();
    let enc = encoding_rs::Encoding::for_label(encoding.as_bytes()).unwrap_or(encoding_rs::UTF_8);
    let (cow, _, _) = enc.decode(&bytes);
    cow.lines().map(|l| l.to_string()).collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let tests_dir = PathBuf::from("tests");
    let mut files = fs::read_dir(&tests_dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| is_txt(p))
        .collect::<Vec<_>>();
    files.sort();

    let mut opt_raw = ParseOptions::default();
    opt_raw.enable_post_validate = false;

    let mut opt = ParseOptions::default();
    opt.enable_post_validate = true;

    for p in files {
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("<unknown>");
        let raw = parse_outline_from_path(&p, &opt_raw, |_| {})?;
        let validated = parse_outline_from_path(&p, &opt, |_| {})?;

        let mut raw_counts: HashMap<(u64, String), u32> = HashMap::new();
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

        if dropped.is_empty() {
            println!("file={} dropped=0", name);
            println!();
            continue;
        }

        let dropped_total: u32 = dropped.iter().map(|x| x.2).sum();
        println!("file={} dropped={}", name, dropped_total);
        let lines = load_lines(&p, &raw.encoding);

        for (line_no, title, cnt) in dropped.iter().take(30) {
            let idx = (*line_no as usize).saturating_sub(1);
            let text = lines.get(idx).map(|s| s.trim()).unwrap_or("");
            let prev = if idx > 0 {
                lines.get(idx - 1).map(|s| s.trim()).unwrap_or("")
            } else {
                ""
            };
            let next = lines.get(idx + 1).map(|s| s.trim()).unwrap_or("");
            println!("  - line={} count={} title={}", line_no, cnt, title);
            println!("    prev={}", prev);
            println!("    this={}", text);
            println!("    next={}", next);
        }
        println!();
    }

    Ok(())
}
