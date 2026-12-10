//! Dump a compiled module's **effective schema tree** for semantic comparison.
//!
//! Usage:
//!   schema <dir>… [--root <module>] [--shuffle <seed>]
//!
//! Loads every `*.yang` under the given directories, compiles, then prints each
//! module's expanded tree (grouping/uses and augment/deviation applied):
//!
//! ```text
//! MODULE <name>
//! depth<TAB>kind<TAB>name<TAB>base-type<TAB>keys
//! ```
//!
//! `base-type` resolves a leaf/leaf-list type through typedefs to its RFC 7950
//! builtin, which is what pyang's `i_type.name` reports; `keys` is the list's
//! key leaf names, comma separated. `--root` limits the dump to one module.
//! `--shuffle` randomizes the upsert order (a determinism check: the tree must
//! not depend on the order files were loaded in).

use std::path::{Path, PathBuf};

use yrepo::{Library, ModuleRecord, Repository, SchemaNode};

const BUILTINS: &[&str] = &[
    "int8",
    "int16",
    "int32",
    "int64",
    "uint8",
    "uint16",
    "uint32",
    "uint64",
    "decimal64",
    "string",
    "boolean",
    "enumeration",
    "bits",
    "binary",
    "leafref",
    "identityref",
    "empty",
    "union",
    "instance-identifier",
];

fn is_builtin(name: &str) -> bool {
    BUILTINS.contains(&name)
}

/// Follow typedefs to the builtin base type, the way a consumer resolves a
/// leaf's type. An unresolved reference is reported as written.
///
/// The starting scope is the node's `origin_module`: a type written inside a
/// grouping resolves in the grouping's module, not in the module that used it
/// (`used_from`/`instance_module` are the wrong scope for typedef lookup).
fn base_type(lib: &Library, node: &SchemaNode, written: &str) -> String {
    let mut current = written.to_string();
    let mut module = node.origin_module().to_string();
    for _ in 0..64 {
        let (prefix, local) = match current.split_once(':') {
            Some((p, l)) => (Some(p), l.to_string()),
            None => (None, current.clone()),
        };
        let owner = match prefix {
            None => lib.module(&module),
            Some(p) => lib
                .module(&module)
                .and_then(|m| m.imports().iter().find(|i| i.prefix == p))
                .and_then(|i| lib.module(&i.module)),
        };
        let Some(owner) = owner else {
            return current;
        };
        if is_builtin(&local) {
            return local;
        }
        let Some(typedef) = owner.typedefs().iter().find(|t| t.name == local) else {
            return current;
        };
        let Some(base) = typedef.base() else {
            return current;
        };
        current = base.to_string();
        module = owner.name().to_string();
    }
    current
}

fn dump_node(lib: &Library, rec: &ModuleRecord, node: &SchemaNode, depth: usize) {
    let ty = node
        .type_name()
        .map(|t| base_type(lib, node, t))
        .unwrap_or_default();
    let list_keys = if node.keys().is_empty() {
        String::new()
    } else {
        node.keys().join(",")
    };
    println!(
        "{depth}\t{}\t{}\t{ty}\t{list_keys}",
        node.kind().as_str(),
        node.name()
    );
    for child in node.children() {
        if let Some(child) = rec.node(*child) {
            dump_node(lib, rec, child, depth + 1);
        }
    }
}

fn dump_module(lib: &Library, rec: &ModuleRecord) {
    println!("MODULE\t{}\t{}", rec.name(), rec.revision().unwrap_or("-"));
    for id in rec.top_nodes() {
        if let Some(node) = rec.node(*id) {
            dump_node(lib, rec, node, 0);
        }
    }
}

fn walk(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else if path.extension().is_some_and(|e| e == "yang") {
            out.push(path);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut root: Option<String> = None;
    let mut shuffle: Option<u64> = None;
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--root" => {
                i += 1;
                root = args.get(i).cloned();
            }
            "--shuffle" => {
                i += 1;
                shuffle = args.get(i).and_then(|s| s.parse().ok());
            }
            dir => dirs.push(PathBuf::from(dir)),
        }
        i += 1;
    }
    if dirs.is_empty() {
        eprintln!("usage: schema <dir>… [--root <module>] [--shuffle <seed>]");
        std::process::exit(2);
    }

    let mut files: Vec<PathBuf> = Vec::new();
    for dir in &dirs {
        walk(dir, &mut files);
    }
    files.sort();
    files.dedup();
    if let Some(seed) = shuffle {
        // A tiny LCG keeps the example dependency-free and reproducible.
        let mut state = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        for i in (1..files.len()).rev() {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let j = (state >> 33) as usize % (i + 1);
            files.swap(i, j);
        }
    }

    let mut repo = Repository::new();
    for file in &files {
        if let Ok(source) = std::fs::read_to_string(file) {
            repo.upsert(file.to_string_lossy().to_string(), source);
        }
    }
    let outcome = repo.compile();
    let Some(lib) = outcome.library else {
        eprintln!("compile produced no library");
        std::process::exit(1);
    };

    let mut names: Vec<String> = lib
        .modules()
        .iter()
        .map(|m| m.name().to_string())
        .filter(|name| root.as_deref().is_none_or(|r| r == name))
        .collect();
    names.sort();
    names.dedup();
    for name in names {
        if let Some(rec) = lib.module(&name) {
            dump_module(&lib, rec);
        }
    }
}
