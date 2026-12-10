//! Dump the statement tree of YANG documents: `statements <file…>`.
//!
//! Dev tool for cross-checking `yrepo`'s parser against an independent
//! implementation (pyang, libyang). One line per statement:
//!
//! ```text
//! depth<TAB>keyword<TAB>arg
//! ```
//!
//! where `keyword` is the exact source text of the keyword and `arg` is the
//! logical (unquoted, folded, concatenated) argument, `-` when there is none.
//! Files without a module root print `ERROR<TAB>path<TAB>reason` instead.
//!
//! The escape rules match `scratch/pyang_dump.py` so the two dumps diff
//! directly:
//!
//! ```text
//! python3 scratch/pyang_dump.py mods/*.yang > pyang.txt
//! cargo run --quiet --example statements -- mods/*.yang > yrepo.txt
//! diff pyang.txt yrepo.txt
//! ```

use std::collections::HashMap;
use std::fs;

use yrepo::{Repository, Statement};

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn dump(stmt: &Statement, depth: usize, source: &str) {
    let keyword = stmt
        .keyword
        .as_ref()
        .map(|r| &source[r.clone()])
        .unwrap_or("");
    let arg = match stmt.arg.as_ref() {
        Some(arg) => escape(&arg.logical),
        None => "-".to_string(),
    };
    println!("{depth}\t{keyword}\t{arg}");
    for child in &stmt.children {
        dump(child, depth + 1, source);
    }
}

fn main() {
    let mut files: Vec<String> = std::env::args().skip(1).collect();
    if files.is_empty() {
        eprintln!("usage: statements <file.yang…>");
        std::process::exit(2);
    }
    files.sort();

    let mut sources: HashMap<String, String> = HashMap::new();
    let mut repo = Repository::new();
    for file in &files {
        let Ok(source) = fs::read_to_string(file) else {
            eprintln!("skip {file}: unreadable");
            continue;
        };
        repo.upsert(file.clone(), source.clone());
        sources.insert(file.clone(), source);
    }
    repo.compile();

    for file in &files {
        let Some(source) = sources.get(file) else {
            continue;
        };
        match repo.statement(file) {
            Some(root) => {
                println!("BEGIN\t{file}");
                dump(root, 0, source);
                println!("END");
            }
            None => println!("ERROR\t{file}\tno module root"),
        }
    }
}
