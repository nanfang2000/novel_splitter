use std::{fs, path::PathBuf};

use novel_splitter::{diagnose_path, DiagnoseOptions, ParseOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.is_empty() {
        return Err("need txt path".into());
    }
    let path = PathBuf::from(&args[0]);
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
    let report = diagnose_path(&path, &parse_options, &diag_options)?;

    if let Some(out) = json_out {
        let json = serde_json::to_string_pretty(&report)?;
        if let Some(p) = out {
            fs::write(p, json)?;
        } else {
            println!("{}", json);
        }
    } else {
        println!("file={}", report.file);
        println!("encoding={}", report.encoding);
        println!(
            "ms: suggest={} raw_parse={} validated_parse={}",
            report.ms.suggest, report.ms.raw_parse, report.ms.validated_parse
        );
        println!(
            "chapters: raw={} validated={} dropped={}",
            report.chapters.raw, report.chapters.validated, report.chapters.dropped
        );
        println!("volumes={}", report.volumes);

        println!("suggested_rule_sets:");
        for r in &report.suggested_rule_sets {
            println!("- {}", r);
        }

        println!("suggest_stats:");
        for s in &report.suggest_stats {
            println!("- {:?}: {}", s.rule_set, s.hits);
        }

        if !report.dropped_samples.is_empty() {
            println!("dropped_samples:");
            for s in report.dropped_samples.iter().take(20) {
                println!(
                    "- line={} count={} title={} text={}",
                    s.line, s.count, s.title, s.text
                );
            }
        }
    }

    Ok(())
}
