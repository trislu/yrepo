//! Print the raw token stream of YANG documents: `tokens <file…>`.
//!
//! Dev tool for the hand-written parser (D21): kind, byte range and raw text,
//! one token per line. First thing to run when a highlight, format or fold
//! result looks wrong, because the token stream is what the semantic-token pass
//! consumes.

use std::fs;

use yrepo::Repository;

fn main() {
    let mut files: Vec<String> = std::env::args().skip(1).collect();
    if files.is_empty() {
        eprintln!("usage: tokens <file.yang…>");
        std::process::exit(2);
    }
    files.sort();
    let mut repo = Repository::new();
    for file in &files {
        let source = match fs::read_to_string(file) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{file}: {e}");
                continue;
            }
        };
        repo.upsert(file.clone(), source);
        println!("== {file}");
        for token in repo.tokens(file).unwrap_or(&[]) {
            println!(
                "{:>6}..{:<6} {:<9} {:?}",
                token.range.start,
                token.range.end,
                token.kind.as_str(),
                token.text
            );
        }
    }
}
