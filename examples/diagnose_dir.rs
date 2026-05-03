use std::{fs, path::PathBuf};

use novel_splitter::{diagnose_dir, DiagnoseOptions, ParseOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let dir = args.get(0).map(|s| PathBuf::from(s)).unwrap_or(PathBuf::from("tests"));

    let mut json_out: Option<Option<PathBuf>> = None;
    let mut i = 1usize;
    while i < args.len() {
        if args[i] == "--json" {
            let out = if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                i += 1;
                Some(PathBuf::from(&args[i]))
            } else {
                None
            };
            json_out = Some(out);
        }
        i += 1;
    }

    let parse_options = ParseOptions::default();
    let diag_options = DiagnoseOptions::default();
    let reports = diagnose_dir(&dir, &parse_options, &diag_options)?;

    if let Some(out) = json_out {
        let json = serde_json::to_string_pretty(&reports)?;
        if let Some(p) = out {
            fs::write(p, json)?;
        } else {
            println!("{}", json);
        }
    } else {
        for r in &reports {
            println!("file={}", r.file);
            println!(
                "  score={} chapters(validated/raw/dropped)={}/{}/{} ms(suggest/validated)={}/{}",
                r.health.score,
                r.chapters.validated,
                r.chapters.raw,
                r.chapters.dropped,
                r.ms.suggest,
                r.ms.validated_parse
            );
            for s in r.health.recommendations.iter().take(2) {
                println!("  - {}", s);
            }
        }
    }

    Ok(())
}
