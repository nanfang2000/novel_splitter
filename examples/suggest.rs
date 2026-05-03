use novel_splitter::{suggest_rule_sets_from_path_multi, ParseOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).expect("need txt path");
    let segments = std::env::args()
        .nth(2)
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(3);
    let segment_bytes = std::env::args()
        .nth(3)
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(256 * 1024);
    let max_lines_per_segment = std::env::args()
        .nth(4)
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(2000);

    let options = ParseOptions::default();
    let s = suggest_rule_sets_from_path_multi(
        &path,
        &options,
        segments,
        segment_bytes,
        max_lines_per_segment,
    )?;

    println!("encoding={}", s.encoding);
    println!("segments={}", segments);
    println!("segment_bytes={}", segment_bytes);
    println!("max_lines_per_segment={}", max_lines_per_segment);

    println!("recommended:");
    for r in &s.recommended {
        println!("- {:?}", r);
    }

    println!("stats:");
    for st in &s.stats {
        println!("- {:?}: {}", st.rule_set, st.hits);
    }

    Ok(())
}
