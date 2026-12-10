//! Regression: the compiled schema tree must not depend on upsert order.
//!
//! Two copies of the same `(name, revision)` module can carry different content
//! (real trees do: `bc`/`nbc` fixture pairs, stale mirrors), and a submodule can
//! appear twice too. Without a deterministic tie-break the winner was whichever
//! copy happened to be loaded (or, with batch reads, scheduled) first, so the
//! same workspace produced different schema trees per run.
//!
//! The rule now: a clean copy beats a broken one; among equally clean (or
//! equally broken) copies the smaller URL wins. This test compiles the same
//! module set in both orders and compares the full expanded tree.

use yrepo::{Repository, SchemaNode};

const A: &str = r#"module dup {
  namespace "urn:dup";
  prefix d;
  revision 2024-01-01;
  include sub;
  container top {
    leaf from-a { type string; }
  }
}"#;

const B: &str = r#"module dup {
  namespace "urn:dup";
  prefix d;
  revision 2024-01-01;
  include sub;
  container top {
    leaf from-b { type uint8; }
    list l { key "k"; leaf k { type string; } }
  }
}"#;

const SUB_A: &str = r#"submodule sub {
  belongs-to dup { prefix d; }
  leaf from-sub-a { type string; }
}"#;

const SUB_B: &str = r#"submodule sub {
  belongs-to dup { prefix d; }
  leaf from-sub-b { type string; }
}"#;

const AUGMENTER: &str = r#"module aug {
  namespace "urn:aug";
  prefix a;
  import dup { prefix d; }
  augment "/d:top" {
    leaf from-aug { type boolean; }
  }
}"#;

fn tree(repo: &Repository) -> Vec<String> {
    let out = repo.compile();
    let lib = out.library.expect("library");
    let rec = lib.module("dup").expect("dup");
    let mut lines = Vec::new();
    fn walk(rec: &yrepo::ModuleRecord, node: &SchemaNode, depth: usize, out: &mut Vec<String>) {
        out.push(format!(
            "{depth}\t{}\t{}\t{}\t{}",
            node.kind().as_str(),
            node.name(),
            node.type_name().unwrap_or(""),
            node.keys().join(",")
        ));
        for child in node.children() {
            if let Some(child) = rec.node(*child) {
                walk(rec, child, depth + 1, out);
            }
        }
    }
    for id in rec.top_nodes() {
        if let Some(node) = rec.node(*id) {
            walk(rec, node, 0, &mut lines);
        }
    }
    lines
}

fn compile(files: &[(&str, &str)]) -> Repository {
    let mut repo = Repository::new();
    for (url, source) in files {
        repo.upsert(url.to_string(), source.to_string());
    }
    repo
}

#[test]
fn schema_tree_does_not_depend_on_upsert_order() {
    let forward = compile(&[
        ("/a/dup.yang", A),
        ("/b/sub.yang", SUB_A),
        ("/c/aug.yang", AUGMENTER),
    ]);
    let reverse = compile(&[
        ("/c/aug.yang", AUGMENTER),
        ("/b/sub.yang", SUB_A),
        ("/a/dup.yang", A),
    ]);
    assert_eq!(tree(&forward), tree(&reverse));
}

/// Among equally clean duplicates the smaller URL wins, whichever came first.
#[test]
fn equal_duplicates_resolve_by_url() {
    let forward = compile(&[("/a/dup.yang", A), ("/b/dup.yang", B)]);
    let reverse = compile(&[("/b/dup.yang", B), ("/a/dup.yang", A)]);
    let lines = tree(&forward);
    assert_eq!(lines, tree(&reverse));
    assert!(
        lines.iter().any(|l| l.contains("from-a")),
        "the smaller URL should win: {lines:?}"
    );
}

/// A duplicated submodule resolves by URL too.
#[test]
fn duplicate_submodules_resolve_by_url() {
    let forward = compile(&[
        ("/a/dup.yang", A),
        ("/b/sub.yang", SUB_A),
        ("/c/sub.yang", SUB_B),
    ]);
    let reverse = compile(&[
        ("/c/sub.yang", SUB_B),
        ("/b/sub.yang", SUB_A),
        ("/a/dup.yang", A),
    ]);
    let lines = tree(&forward);
    assert_eq!(lines, tree(&reverse));
    assert!(
        lines.iter().any(|l| l.contains("from-sub-a")),
        "the smaller URL should win: {lines:?}"
    );
}
