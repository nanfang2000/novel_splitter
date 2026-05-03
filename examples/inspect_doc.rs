use novel_splitter::{
    parse_outline_from_document_dir, parse_outline_from_document_path, DocumentDirImport, ParseOptions,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("need path")?;
    let options = ParseOptions::default();
    let p = std::path::PathBuf::from(path);
    let (merged_path, outline) = if p.is_dir() {
        let DocumentDirImport { merged_path, outline } =
            parse_outline_from_document_dir(p, &options, |_| {})?;
        (Some(merged_path), outline)
    } else {
        (None, parse_outline_from_document_path(p, &options, |_| {})?)
    };

    println!("encoding={}", outline.encoding);
    println!("volumes={}", outline.volumes.len());
    println!("chapters={}", outline.chapters.len());
    for ch in outline.chapters.iter().take(3) {
        println!("head: {} | {}", ch.volume, ch.title);
    }
    for ch in outline.chapters.iter().rev().take(3).rev() {
        println!("tail: {} | {}", ch.volume, ch.title);
    }
    if let Some(p) = merged_path {
        println!("merged_path={}", p.display());
    }
    Ok(())
}
