//! Hand-written YANG syntax layer (D21).
//!
//! `docs/parser-recovery-feasibility.md` replaces the tree-sitter grammar with
//! a scanner (`lexer`) plus a recursive-descent statement parser (`parser`).
//! The parser owns the document views ([`crate::syntax::ParsedDoc`]: statement
//! tree, comments, raw tokens, parse errors), so `crate::syntax` only holds the
//! model types and the entry points.

pub(crate) mod lexer;
pub(crate) mod parser;
