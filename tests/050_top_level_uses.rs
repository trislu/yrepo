//! Regression: a module-level `uses` instantiates its nodes.
//!
//! The openconfig modules put `uses <grouping>;` at module level. The top-level
//! walk only accepted data-node statements, so those modules compiled to an
//! empty schema tree — even when the grouping was local and the only failing
//! thing was an unrelated import.

use yrepo::{DiagnosticCode, Repository};

const MODULE: &str = r#"module top-uses {
  namespace "urn:tu";
  prefix tu;
  import missing-module { prefix mm; }
  grouping top {
    container c { leaf x { type string; } }
  }
  uses top;
}"#;

#[test]
fn top_level_uses_instantiates_its_nodes() {
    let mut repo = Repository::new();
    repo.upsert("/top-uses.yang", MODULE);
    let out = repo.compile();
    let lib = out.library.expect("library");
    let rec = lib.module("top-uses").expect("module");
    let names: Vec<&str> = rec
        .top_nodes()
        .iter()
        .filter_map(|id| rec.node(*id))
        .map(|n| n.name())
        .collect();
    assert_eq!(names, vec!["c"], "top-level uses expanded: {names:?}");
}

/// The unresolved import is still reported; expanding the local grouping does
/// not silence it.
#[test]
fn top_level_uses_keeps_the_unresolved_import_diagnostic() {
    let mut repo = Repository::new();
    repo.upsert("/top-uses.yang", MODULE);
    let out = repo.compile();
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::UnresolvedImport),
        "diagnostics: {:?}",
        out.diagnostics
    );
}
