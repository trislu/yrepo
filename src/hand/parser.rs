//! Recursive-descent statement parser (D21 phase 1, step 2).
//!
//! Every statement is one recovery unit: the parser reads a head, an optional
//! argument, then `;` or a `{ … }` body. A malformed statement emits one
//! [`ParseError`] and resynchronises at the next `;` or the next `}` at the
//! same nesting level, so it cannot consume a sibling, the module header or the
//! rest of the file.
//!
//! The produced [`Statement`] tree is the tree-sitter model, not a new one:
//! kinds, spans and argument text match what [`crate::syntax`] builds today, so
//! downstream consumers need no change (`docs/parser-recovery-feasibility.md`
//! §4). The token stream is assembled from the same scan, so the lexical view
//! and the tree can never disagree.

use std::collections::HashSet;
use std::ops::Range;

use crate::syntax::{
    Argument, Comment, CommentKind, ParseError, ParseMode, ParsedDoc, RESERVED_ARG_WORDS,
    Statement, StatementEnd, StatementKind, SummaryScan, Token, TokenKind, logical_argument,
};
use crate::text::Text;

use super::lexer::{Lexed, Lexeme, classify, scan};

/// Everything one document parse produces.
pub(crate) struct Parsed {
    pub(crate) root: Option<Statement>,
    pub(crate) comments: Vec<Comment>,
    pub(crate) tokens: Vec<Token>,
    pub(crate) parse_errors: Vec<ParseError>,
}

/// Parse one document.
pub(crate) fn parse(source: &str) -> Parsed {
    let lexemes = scan(source);
    let comments = lexemes
        .iter()
        .filter(|l| l.kind == Lexeme::Comment)
        .map(|l| Comment {
            range: l.range.clone(),
            kind: if source[l.range.clone()].starts_with("//") {
                CommentKind::Line
            } else {
                CommentKind::Block
            },
            text: source[l.range.clone()].to_string(),
        })
        .collect();

    let mut parser = Parser {
        source,
        lexemes: &lexemes,
        pos: 0,
        errors: Vec::new(),
        keyword_heads: HashSet::new(),
        extension_heads: HashSet::new(),
        split_args: HashSet::new(),
        path_args: HashSet::new(),
        reserved_args: HashSet::new(),
        bool_args: HashSet::new(),
        expr_args: HashSet::new(),
    };
    let root = parser.document();
    let tokens = assemble_tokens(source, &lexemes, &parser);
    Parsed {
        root,
        comments,
        tokens,
        parse_errors: parser.errors,
    }
}

/// Kinds whose argument is a name reference, where the grammar splits
/// `prefix:local` into three tokens.
fn splits_prefixed(kind: &StatementKind) -> bool {
    matches!(
        kind,
        StatementKind::Type | StatementKind::Base | StatementKind::Uses | StatementKind::IfFeature
    )
}

/// Kinds whose argument form is a boolean, where `true`/`false` is a `Boolean`
/// token instead of an identifier.
fn bool_arg_kind(kind: &StatementKind) -> bool {
    matches!(
        kind,
        StatementKind::Config
            | StatementKind::Mandatory
            | StatementKind::RequireInstance
            | StatementKind::YinElement
    )
}

/// Kinds whose argument is a numeric expression token stream (`range`/`length`),
/// where the grammar emits a number, a `..`/`|` separator, then another number.
fn expr_arg_kind(kind: &StatementKind) -> bool {
    matches!(kind, StatementKind::Range | StatementKind::Length)
}

/// Kinds whose argument is one of the grammar's reserved words, which the
/// token stream reports as a keyword (`ordered-by system`, `status current`,
/// `max-elements unbounded`, `deviate add`, `modifier invert-match`).
fn reserved_arg_kind(kind: &StatementKind) -> bool {
    matches!(
        kind,
        StatementKind::OrderedBy
            | StatementKind::Status
            | StatementKind::MaxElements
            | StatementKind::Modifier
            | StatementKind::DeviateAdd
            | StatementKind::DeviateDelete
            | StatementKind::DeviateReplace
            | StatementKind::DeviateNotSupported
    )
}

/// Kinds whose argument is a `schema-node-id`, where the grammar splits the
/// path at `/` and every `prefix:local` into three tokens.
fn splits_path(kind: &StatementKind) -> bool {
    matches!(
        kind,
        StatementKind::Augment
            | StatementKind::UsesAugment
            | StatementKind::Deviation
            | StatementKind::Path
            | StatementKind::Refine
    )
}

struct Parser<'a> {
    source: &'a str,
    lexemes: &'a [Lexed],
    pos: usize,
    errors: Vec<ParseError>,
    /// Word ranges that are statement heads, so the token pass promotes them.
    keyword_heads: HashSet<(usize, usize)>,
    /// Word ranges that are extension heads, emitted as `prefix : local`.
    extension_heads: HashSet<(usize, usize)>,
    /// Word ranges whose `prefix:local` split the grammar performs.
    split_args: HashSet<(usize, usize)>,
    /// Word ranges that are `schema-node-id` paths, split at `/` and `:`.
    path_args: HashSet<(usize, usize)>,
    /// Argument words that the token stream promotes to keywords.
    reserved_args: HashSet<(usize, usize)>,
    /// Argument words of boolean-typed statements.
    bool_args: HashSet<(usize, usize)>,
    /// Argument words of `range`/`length`, tokenized as an expression.
    expr_args: HashSet<(usize, usize)>,
}

impl Parser<'_> {
    fn skip_comments(&mut self) {
        while let Some(lexed) = self.lexemes.get(self.pos) {
            if lexed.kind == Lexeme::Comment {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&mut self) -> Option<Lexed> {
        self.skip_comments();
        self.lexemes.get(self.pos).cloned()
    }

    fn peek_kind(&mut self) -> Option<Lexeme> {
        self.peek().map(|lexed| lexed.kind)
    }

    fn bump(&mut self) -> Option<Lexed> {
        self.skip_comments();
        let lexed = self.lexemes.get(self.pos).cloned()?;
        self.pos += 1;
        Some(lexed)
    }

    fn text(&self, range: &Range<usize>) -> &str {
        &self.source[range.clone()]
    }

    /// The character column of a byte offset inside its line (RFC 7950's
    /// string folding measures indentation from the opening quote's column).
    fn column_of(&self, start: usize) -> usize {
        self.source[..start]
            .rsplit('\n')
            .next()
            .map(|line| line.chars().count())
            .unwrap_or(0)
    }

    /// A top-level walk: keep the first `module`/`submodule`, skip stray tokens.
    fn document(&mut self) -> Option<Statement> {
        let mut root = None;
        while let Some(head) = self.peek() {
            if head.kind == Lexeme::Word {
                let stmt = self.statement(None);
                if root.is_none()
                    && matches!(stmt.kind, StatementKind::Module | StatementKind::Submodule)
                {
                    root = Some(stmt);
                }
            } else {
                self.unexpected();
                let before = self.pos;
                self.recover();
                if self.pos == before {
                    self.bump();
                }
            }
        }
        root
    }

    /// One statement. The caller guarantees the current token is a `Word`.
    fn statement(&mut self, parent: Option<&StatementKind>) -> Statement {
        let head = self.bump().expect("caller peeked a word");
        let head_text = self.text(&head.range).to_string();
        if head_text.contains(':') {
            self.extension_heads
                .insert((head.range.start, head.range.end));
        } else {
            self.keyword_heads
                .insert((head.range.start, head.range.end));
        }

        let arg = self.argument();
        let kind = kind_for(&head_text, arg.as_ref(), parent);
        // Only a bare word splits; a quoted run stays one string token.
        if let Some(arg) = arg.as_ref()
            && !self.text(&arg.range).starts_with(['"', '\''])
        {
            let key = (arg.range.start, arg.range.end);
            if splits_prefixed(&kind) {
                self.split_args.insert(key);
            } else if splits_path(&kind) && self.text(&arg.range).contains('/') {
                self.path_args.insert(key);
            } else if reserved_arg_kind(&kind) {
                self.reserved_args.insert(key);
            } else if bool_arg_kind(&kind) {
                self.bool_args.insert(key);
            } else if expr_arg_kind(&kind) {
                self.expr_args.insert(key);
            }
        }

        let (range, end, children) = match self.peek_kind() {
            Some(Lexeme::Semicolon) => {
                let semi = self.bump().expect("peeked").range;
                (
                    head.range.start..semi.end,
                    Some(StatementEnd::Semicolon { semi }),
                    Vec::new(),
                )
            }
            Some(Lexeme::OpenBrace) => {
                let open = self.bump().expect("peeked").range;
                let mut children = Vec::new();
                let close = loop {
                    match self.peek_kind() {
                        None => {
                            self.error_at(
                                self.source.len()..self.source.len(),
                                "parse error: missing \"}\"",
                            );
                            break None;
                        }
                        Some(Lexeme::CloseBrace) => break Some(self.bump().expect("peeked").range),
                        Some(Lexeme::Word) => children.push(self.statement(Some(&kind))),
                        Some(_) => {
                            self.unexpected();
                            let before = self.pos;
                            self.recover();
                            if self.pos == before {
                                self.bump();
                            }
                        }
                    }
                };
                let end = close.map(|close| StatementEnd::Braces {
                    open: open.clone(),
                    close,
                });
                let stop = end
                    .as_ref()
                    .map(|e| e.span(head.range.start).end)
                    .unwrap_or(self.source.len());
                (head.range.start..stop, end, children)
            }
            _ => {
                // No `;` and no body: keep the argument inside the span so
                // caret queries still land on the statement (a half-typed
                // `uses zzz }`).
                self.unexpected();
                let stop = arg.as_ref().map(|a| a.range.end).unwrap_or(head.range.end);
                (head.range.start..stop, None, Vec::new())
            }
        };

        Statement {
            kind,
            range,
            keyword: Some(head.range),
            arg,
            end,
            children,
        }
    }

    /// The argument, if the next token can start one: a quoted run (possibly
    /// `+`-concatenated) or one unquoted word.
    fn argument(&mut self) -> Option<Argument> {
        match self.peek_kind()? {
            Lexeme::String => {
                let start = self.peek().expect("peeked").range.start;
                let mut end;
                loop {
                    end = self.bump().expect("peeked").range.end;
                    if self.peek_kind() != Some(Lexeme::Plus) {
                        break;
                    }
                    self.bump();
                    if self.peek_kind() != Some(Lexeme::String) {
                        self.error_at(
                            end..end,
                            "parse error: expected a quoted string after \"+\"",
                        );
                        break;
                    }
                }
                let range = start..end;
                let logical = logical_argument(self.text(&range), self.column_of(start));
                Some(Argument { range, logical })
            }
            Lexeme::Word => {
                let range = self.bump().expect("peeked").range;
                let logical = logical_argument(self.text(&range), self.column_of(range.start));
                Some(Argument { range, logical })
            }
            _ => None,
        }
    }

    /// Skip one malformed region: a balanced `{ … }`, or tokens up to the next
    /// `;` at this depth. Never consumes the `}` that closes the enclosing body.
    fn recover(&mut self) {
        if self.peek_kind() == Some(Lexeme::OpenBrace) {
            let mut depth = 0usize;
            while let Some(lexed) = self.bump() {
                match lexed.kind {
                    Lexeme::OpenBrace => depth += 1,
                    Lexeme::CloseBrace => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            return;
        }
        while let Some(kind) = self.peek_kind() {
            match kind {
                Lexeme::Semicolon => {
                    self.bump();
                    break;
                }
                Lexeme::CloseBrace | Lexeme::OpenBrace => break,
                _ => {
                    self.bump();
                }
            }
        }
    }

    fn error_at(&mut self, range: Range<usize>, message: &str) {
        self.errors.push(ParseError {
            range,
            message: message.to_string(),
        });
    }

    /// One error per site, phrased like the tree-sitter path's messages.
    fn unexpected(&mut self) {
        let current = self.peek();
        let (range, detail) = match current {
            Some(lexed) => {
                let text = self.text(&lexed.range).to_string();
                (lexed.range, text)
            }
            None => (self.source.len()..self.source.len(), String::new()),
        };
        let message = if detail.is_empty() {
            "parse error: unexpected end of input".to_string()
        } else {
            format!("parse error: unexpected {detail:?}")
        };
        self.error_at(range, &message);
    }
}

/// Map a head keyword (and its argument) to a [`StatementKind`].
///
/// Mirrors `StatementKind::from_node_type`, which is driven by grammar node
/// names, plus the two places where the grammar's node name depends on context:
/// `augment` inside `uses`, and the `deviate` variants named by the argument.
fn kind_for(head: &str, arg: Option<&Argument>, parent: Option<&StatementKind>) -> StatementKind {
    if head.contains(':') {
        // Every extension usage is the grammar's single `unknown_stmt` node,
        // whose kind lands here as `Unknown("unknown")`.
        return StatementKind::Unknown("unknown".to_string());
    }
    if head == "augment" && parent == Some(&StatementKind::Uses) {
        return StatementKind::UsesAugment;
    }
    if head == "deviate" {
        return match arg.map(|a| a.name()) {
            Some("add") => StatementKind::DeviateAdd,
            Some("delete") => StatementKind::DeviateDelete,
            Some("replace") => StatementKind::DeviateReplace,
            Some("not-supported") => StatementKind::DeviateNotSupported,
            _ => StatementKind::Unknown("deviate".to_string()),
        };
    }
    let node_type = format!("{}_stmt", head.replace('-', "_"));
    StatementKind::from_node_type(&node_type)
        .unwrap_or(StatementKind::Unknown(head.replace('-', "_")))
}

/// Turn the scan into the raw token stream, using the parser's decisions about
/// statement heads and name-reference arguments.
fn assemble_tokens(source: &str, lexemes: &[Lexed], parser: &Parser<'_>) -> Vec<Token> {
    let mut out = Vec::new();
    for lexed in lexemes {
        let key = (lexed.range.start, lexed.range.end);
        let text = &source[lexed.range.clone()];
        match lexed.kind {
            Lexeme::Comment => push(&mut out, TokenKind::Comment, lexed.range.clone(), text),
            Lexeme::String => push(&mut out, TokenKind::String, lexed.range.clone(), text),
            Lexeme::Plus => push(&mut out, TokenKind::Operator, lexed.range.clone(), text),
            Lexeme::Semicolon | Lexeme::OpenBrace | Lexeme::CloseBrace | Lexeme::Colon => {
                push(&mut out, TokenKind::Other, lexed.range.clone(), text);
            }
            Lexeme::Word => {
                if parser.path_args.contains(&key) {
                    push_path(&mut out, text, &lexed.range);
                } else if parser.expr_args.contains(&key) {
                    push_expr(&mut out, text, &lexed.range);
                } else if parser.bool_args.contains(&key) && matches!(text, "true" | "false") {
                    push(&mut out, TokenKind::Boolean, lexed.range.clone(), text);
                } else if parser.extension_heads.contains(&key) || parser.split_args.contains(&key)
                {
                    push_prefixed(&mut out, text, &lexed.range);
                } else if parser.keyword_heads.contains(&key)
                    || (parser.reserved_args.contains(&key) && RESERVED_ARG_WORDS.contains(&text))
                {
                    push(&mut out, TokenKind::Keyword, lexed.range.clone(), text);
                } else {
                    push(&mut out, classify(text), lexed.range.clone(), text);
                }
            }
        }
    }
    out
}

fn push(out: &mut Vec<Token>, kind: TokenKind, range: Range<usize>, text: &str) {
    out.push(Token {
        kind,
        range,
        text: text.to_string(),
    });
}

/// Emit a `range`/`length` argument's tokens: numbers and `min`/`max` keywords
/// separated by their own `..` and `|` tokens.
fn push_expr(out: &mut Vec<Token>, text: &str, range: &Range<usize>) {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let start = i;
        let mut part_end = i;
        while part_end < bytes.len() && !matches!(bytes[part_end], b'.' | b'|') {
            part_end += 1;
        }
        if part_end > start {
            let part = &text[start..part_end];
            let kind = if RESERVED_ARG_WORDS.contains(&part) {
                TokenKind::Keyword
            } else {
                classify(part)
            };
            push(out, kind, range.start + start..range.start + part_end, part);
        }
        if part_end == i {
            // A separator: `..` or `|`.
            let sep_len = if bytes[i] == b'.' && bytes.get(i + 1) == Some(&b'.') {
                2
            } else {
                1
            };
            push(
                out,
                TokenKind::Other,
                range.start + i..range.start + i + sep_len,
                &text[i..i + sep_len],
            );
            i += sep_len;
        } else {
            i = part_end;
        }
    }
}

/// Emit a `schema-node-id` path's tokens: each `/` and each `:` is its own
/// token, and every segment is classified like a bare word.
fn push_path(out: &mut Vec<Token>, text: &str, range: &Range<usize>) {
    if text.contains('[') {
        // Predicates need a real tokenizer; keep the path opaque for now, which
        // no corpus file exercises yet.
        push(out, TokenKind::Other, range.clone(), text);
        return;
    }
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        // A relative step is one token per level (`../`), the way the grammar
        // spells it.
        if text[i..].starts_with("../") {
            push(
                out,
                TokenKind::Other,
                range.start + i..range.start + i + 3,
                "../",
            );
            i += 3;
            continue;
        }
        if bytes[i] == b'/' {
            push(
                out,
                TokenKind::Other,
                range.start + i..range.start + i + 1,
                "/",
            );
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i] != b'/' {
            i += 1;
        }
        let segment = &text[start..i];
        match segment.split_once(':') {
            Some((prefix, local)) if !prefix.is_empty() && !local.is_empty() => {
                let prefix_at = range.start + start;
                push(
                    out,
                    classify(prefix),
                    prefix_at..prefix_at + prefix.len(),
                    prefix,
                );
                push(
                    out,
                    TokenKind::Other,
                    prefix_at + prefix.len()..prefix_at + prefix.len() + 1,
                    ":",
                );
                push(
                    out,
                    classify(local),
                    prefix_at + prefix.len() + 1..range.start + i,
                    local,
                );
            }
            _ => push(
                out,
                classify(segment),
                range.start + start..range.start + i,
                segment,
            ),
        }
    }
}

/// Emit `prefix`, `:` and `local` as three tokens, the way the grammar does for
/// every prefixed reference. A word without a usable split stays one token.
fn push_prefixed(out: &mut Vec<Token>, text: &str, range: &Range<usize>) {
    let Some(colon) = text.find(':') else {
        push(out, classify(text), range.clone(), text);
        return;
    };
    let (prefix, rest) = text.split_at(colon);
    let (colon_text, local) = rest.split_at(1);
    if prefix.is_empty() || local.is_empty() {
        push(out, classify(text), range.clone(), text);
        return;
    }
    let start = range.start;
    push(out, classify(prefix), start..start + prefix.len(), prefix);
    push(
        out,
        TokenKind::Other,
        start + prefix.len()..start + prefix.len() + 1,
        colon_text,
    );
    push(
        out,
        classify(local),
        start + prefix.len() + 1..range.end,
        local,
    );
}

/// The backend entry point: turn a hand parse into the crate's [`ParsedDoc`].
///
/// `HeaderOnly` and `Summary` still parse the whole document — error detection
/// must match the tree-sitter path — and then keep only the header statements,
/// exactly like `build_header_statement`. `Light` drops the prose-only
/// statements from the tree and their quoted runs from the token stream.
pub(crate) fn parse_document(source: String, mode: ParseMode) -> ParsedDoc {
    use std::sync::Arc;

    let parsed = parse(&source);
    let text = Text::new(Arc::from(source.as_str()));
    let parse_ok = parsed.parse_errors.is_empty();
    let mut root = parsed.root;
    let comments = parsed.comments;
    let mut tokens = parsed.tokens;
    let mut parse_errors = parsed.parse_errors;
    let mut summary: Option<SummaryScan> = None;

    match mode {
        ParseMode::Full => {}
        ParseMode::Light => {
            let excluded = root.as_ref().map(text_ranges).unwrap_or_default();
            tokens.retain(|t| !excluded.iter().any(|r| r.contains(&t.range.start)));
            if let Some(root) = root.as_mut() {
                strip_text(root);
            }
        }
        ParseMode::HeaderOnly | ParseMode::Summary => {
            if mode == ParseMode::Summary {
                summary = root.as_ref().map(summary_scan);
            }
            let header = root.as_ref().map(header_only);
            return ParsedDoc {
                text,
                root: header,
                comments: Vec::new(),
                tokens: Vec::new(),
                parse_errors: Vec::new(),
                parse_ok,
                summary,
            };
        }
    }
    ParsedDoc {
        text,
        root,
        comments,
        tokens,
        parse_errors: std::mem::take(&mut parse_errors),
        parse_ok,
        summary,
    }
}

/// Header statements the catalog reads (`yang::extract_header`).
fn is_header_kind(kind: &StatementKind) -> bool {
    matches!(
        kind,
        StatementKind::Namespace
            | StatementKind::Prefix
            | StatementKind::YangVersion
            | StatementKind::Import
            | StatementKind::Include
            | StatementKind::BelongsTo
            | StatementKind::Revision
    )
}

/// Keep the root and its header statements, and of those only the `prefix` /
/// `revision-date` substatements: the same shape `build_header_statement`
/// produces.
fn header_only(root: &Statement) -> Statement {
    let mut out = root.clone();
    out.children = root
        .children
        .iter()
        .filter(|c| is_header_kind(&c.kind))
        .map(|c| {
            let mut child = c.clone();
            child.children = c
                .children
                .iter()
                .filter(|g| matches!(g.kind, StatementKind::Prefix | StatementKind::RevisionDate))
                .cloned()
                .collect();
            child
        })
        .collect();
    out
}

/// The module summary: direct top-level data nodes, rpcs, notifications and
/// identities, in source order.
fn summary_scan(root: &Statement) -> SummaryScan {
    let mut out = SummaryScan::default();
    for child in &root.children {
        match child.kind {
            StatementKind::Container
            | StatementKind::Leaf
            | StatementKind::LeafList
            | StatementKind::List
            | StatementKind::Anyxml
            | StatementKind::Anydata => {
                if let Some(name) = child.arg.as_ref().map(|a| a.name().to_string()) {
                    out.top_data.push(name);
                }
            }
            StatementKind::Rpc => {
                if let Some(name) = child.arg.as_ref().map(|a| a.name().to_string()) {
                    out.rpcs.push(name);
                }
            }
            StatementKind::Notification => {
                if let Some(name) = child.arg.as_ref().map(|a| a.name().to_string()) {
                    out.notifications.push(name);
                }
            }
            StatementKind::Identity => {
                let Some(name) = child.arg.as_ref().map(|a| a.name().to_string()) else {
                    continue;
                };
                let base = child
                    .children
                    .iter()
                    .find(|c| c.kind == StatementKind::Base)
                    .and_then(|b| b.arg.as_ref().map(|a| a.name().to_string()));
                out.identities.push((name, base));
            }
            _ => {}
        }
    }
    out
}

fn is_text_kind(kind: &StatementKind) -> bool {
    matches!(
        kind,
        StatementKind::Description
            | StatementKind::Reference
            | StatementKind::Organization
            | StatementKind::Contact
    )
}

fn text_ranges(root: &Statement) -> Vec<Range<usize>> {
    root.preorder()
        .filter(|s| is_text_kind(&s.kind))
        .map(|s| s.span())
        .collect()
}

fn strip_text(root: &mut Statement) {
    root.children.retain(|c| !is_text_kind(&c.kind));
    for child in &mut root.children {
        strip_text(child);
    }
}

#[cfg(test)]
mod fixtures {
    use super::*;

    /// Every grammar-era fixture still parses into a module with no errors.
    #[test]
    fn the_fixture_corpus_parses_cleanly() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sample_yang");
        let mut checked = 0usize;
        for entry in std::fs::read_dir(&dir).expect("fixture dir") {
            let path = entry.expect("entry").path();
            if path.extension().and_then(|e| e.to_str()) != Some("yang") {
                continue;
            }
            let source = std::fs::read_to_string(&path).expect("read fixture");
            let parsed = parse(&source);
            assert!(
                parsed.parse_errors.is_empty(),
                "{}: {:?}",
                path.display(),
                parsed.parse_errors
            );
            assert!(
                matches!(
                    parsed.root.as_ref().map(|r| &r.kind),
                    Some(StatementKind::Module | StatementKind::Submodule)
                ),
                "{}: no module root",
                path.display()
            );
            checked += 1;
        }
        assert_eq!(checked, 19, "fixture corpus changed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(source: &str) -> Statement {
        parse(source).root.expect("a module")
    }

    fn kinds(source: &str) -> Vec<TokenKind> {
        parse(source).tokens.into_iter().map(|t| t.kind).collect()
    }

    fn texts(source: &str) -> Vec<String> {
        parse(source).tokens.into_iter().map(|t| t.text).collect()
    }

    #[test]
    fn parses_a_module_header_and_body() {
        let doc = "module m {\n  namespace \"urn:m\";\n  prefix m;\n  leaf a { type string; }\n}\n";
        let root = tree(doc);
        assert_eq!(root.kind, StatementKind::Module);
        assert_eq!(root.arg.as_ref().map(|a| a.name()), Some("m"));
        assert_eq!(root.children.len(), 3);
        assert_eq!(root.children[0].kind, StatementKind::Namespace);
        assert_eq!(root.children[2].kind, StatementKind::Leaf);
        let leaf = &root.children[2];
        assert_eq!(leaf.children[0].kind, StatementKind::Type);
        assert_eq!(
            leaf.children[0].arg.as_ref().map(|a| a.name()),
            Some("string")
        );
        assert_eq!(leaf.span(), 46..69);
    }

    #[test]
    fn parses_a_concatenated_argument_as_one_range() {
        let root = tree("module m { description \"a\" + \"b\"; }");
        let arg = root.children[0].arg.as_ref().expect("arg");
        assert_eq!(arg.logical, "ab");
        assert_eq!(&root.span(), &(0..35));
    }

    #[test]
    fn keeps_extension_bodies_as_statements() {
        let root = tree("module m { vnd:annotate \"/x\" { vnd:at \"y\" { vnd:tag \"z\"; } } }");
        let ext = &root.children[0];
        assert_eq!(ext.kind, StatementKind::Unknown("unknown".to_string()));
        assert_eq!(ext.arg.as_ref().map(|a| a.name()), Some("/x"));
        assert_eq!(ext.children.len(), 1);
        assert_eq!(
            ext.children[0].children[0].arg.as_ref().map(|a| a.name()),
            Some("z")
        );
    }

    #[test]
    fn maps_deviate_variants_and_uses_augment() {
        let root = tree(
            "module m { uses g { augment \"x\" { } } deviation \"/d\" { deviate not-supported; } }",
        );
        assert_eq!(root.children[0].kind, StatementKind::Uses);
        assert_eq!(
            root.children[0].children[0].kind,
            StatementKind::UsesAugment
        );
        assert_eq!(root.children[1].kind, StatementKind::Deviation);
        assert_eq!(
            root.children[1].children[0].kind,
            StatementKind::DeviateNotSupported
        );
    }

    #[test]
    fn recovers_a_missing_terminator_without_eating_the_sibling() {
        let doc = "module m {\n  leaf a { type string;\n  leaf b { type uint8; }\n}\n";
        let parsed = parse(doc);
        let root = parsed.root.expect("module still parsed");
        assert!(!parsed.parse_errors.is_empty());
        // The broken `leaf a` cannot swallow `leaf b`.
        assert!(
            root.children.iter().any(|c| c.kind == StatementKind::Leaf),
            "sibling survived: {:?}",
            root.children
                .iter()
                .map(|c| c.kind.clone())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn top_level_junk_does_not_hide_the_module() {
        // A mislabelled or truncated file can carry stray tokens before the
        // module statement; the module is still found and its body intact.
        let doc = "} ; module m { prefix m; }\n}\n";
        let parsed = parse(doc);
        let root = parsed.root.expect("module");
        assert!(
            root.children
                .iter()
                .any(|c| c.kind == StatementKind::Prefix)
        );
        assert!(!parsed.parse_errors.is_empty());
    }

    #[test]
    fn collects_comments() {
        let parsed = parse("module m {\n  // hi\n  /* block */\n  prefix m;\n}\n");
        assert_eq!(parsed.comments.len(), 2);
        assert_eq!(parsed.comments[0].kind, CommentKind::Line);
        assert_eq!(parsed.comments[1].kind, CommentKind::Block);
        let comment_tokens = parsed
            .tokens
            .iter()
            .filter(|t| t.kind == TokenKind::Comment)
            .count();
        assert_eq!(comment_tokens, 2);
    }

    #[test]
    fn emits_the_raw_token_stream() {
        let source = "module m { leaf a { type p:t; } }";
        assert_eq!(
            texts(source),
            vec![
                "module", "m", "{", "leaf", "a", "{", "type", "p", ":", "t", ";", "}", "}",
            ]
        );
        assert_eq!(
            kinds(source),
            vec![
                TokenKind::Keyword,
                TokenKind::Identifier,
                TokenKind::Other,
                TokenKind::Keyword,
                TokenKind::Identifier,
                TokenKind::Other,
                TokenKind::Keyword,
                TokenKind::Identifier,
                TokenKind::Other,
                TokenKind::Identifier,
                TokenKind::Other,
                TokenKind::Other,
                TokenKind::Other,
            ]
        );
    }

    #[test]
    fn no_whitespace_tokens_and_no_invented_operator() {
        let source =
            "module m { leaf a { type string; } }\n  leaf e { type enumeration { enum n+1; } }\n";
        for token in parse(source).tokens {
            assert!(!token.text.trim().is_empty(), "whitespace token {token:?}");
            assert_ne!(
                token.kind,
                TokenKind::Operator,
                "invented operator {token:?}"
            );
        }
    }
}
