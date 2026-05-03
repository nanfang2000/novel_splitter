use novel_splitter::{parse_outline_from_document_path, ParseOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("need path")?;
    let options = ParseOptions::default();
    let outline = parse_outline_from_document_path(path, &options, |_| {})?;

    println!("encoding={}", outline.encoding);
    println!("volumes={}", outline.volumes.len());
    println!("chapters={}", outline.chapters.len());
    for ch in outline.chapters.iter().take(3) {
        println!("head: {} | {}", ch.volume, ch.title);
    }
    for ch in outline.chapters.iter().rev().take(3).rev() {
        println!("tail: {} | {}", ch.volume, ch.title);
    }
    Ok(())
}

