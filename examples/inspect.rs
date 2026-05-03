use novel_splitter::{parse_outline_from_path, ParseOptions, ProgressEvent};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).expect("need txt path");
    let options = ParseOptions::default();

    let mut volumes = 0u32;
    let mut chapters = 0u32;

    let outline = parse_outline_from_path(&path, &options, |evt| match evt {
        ProgressEvent::Started => {}
        ProgressEvent::VolumeFound { .. } => volumes += 1,
        ProgressEvent::ChapterFound { .. } => chapters += 1,
        ProgressEvent::Done { .. } => {}
    })?;

    println!("encoding={}", outline.encoding);
    println!("volumes={} (events={})", outline.volumes.len(), volumes);
    println!("chapters={} (events={})", outline.chapters.len(), chapters);
    println!("total_lines={}", outline.total_lines);

    let head = outline.chapters.iter().take(5).collect::<Vec<_>>();
    println!("head:");
    for ch in head {
        println!(
            "- {:04} [{}] {} ({}..{})",
            ch.order, ch.volume, ch.title, ch.start_line, ch.end_line
        );
    }

    let tail = outline
        .chapters
        .iter()
        .rev()
        .take(5)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>();
    println!("tail:");
    for ch in tail {
        println!(
            "- {:04} [{}] {} ({}..{})",
            ch.order, ch.volume, ch.title, ch.start_line, ch.end_line
        );
    }

    Ok(())
}

