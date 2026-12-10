//! Syntax layer: the document model the rest of the crate consumes.
//!
//! A document is parsed by the hand-written scanner + recursive-descent parser
//! (`src/hand/`, [D21]) into a [`ParsedDoc`] that owns the source [`Text`] and
//! the derived [`Statement`] tree, comments, the raw token stream and the
//! parse errors. Every downstream layer consumes those views; no tree-sitter
//! types appear here any more.
//!
//! [D21]: see `docs/architecture.md` decision log.

use std::ops::Range;

use crate::text::Text;

/// The YANG keyword (statement) a node represents.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum StatementKind {
    Module,
    Submodule,
    Namespace,
    Prefix,
    YangVersion,
    Import,
    Include,
    BelongsTo,
    Revision,
    RevisionDate,
    Organization,
    Contact,
    Description,
    Reference,
    Container,
    Leaf,
    LeafList,
    List,
    Choice,
    Case,
    Anyxml,
    Anydata,
    Uses,
    Grouping,
    Typedef,
    Type,
    Identity,
    Base,
    Augment,
    UsesAugment,
    Refine,
    Deviation,
    DeviateAdd,
    DeviateDelete,
    DeviateReplace,
    DeviateNotSupported,
    Rpc,
    Action,
    Notification,
    Input,
    Output,
    Config,
    Mandatory,
    Presence,
    Default,
    MinElements,
    MaxElements,
    OrderedBy,
    Status,
    When,
    IfFeature,
    Must,
    Units,
    FractionDigits,
    Range,
    Length,
    Pattern,
    Enum,
    Bit,
    Path,
    RequireInstance,
    Value,
    Position,
    Unique,
    Key,
    Feature,
    Extension,
    Argument,
    YinElement,
    ErrorMessage,
    ErrorAppTag,
    Modifier,
    /// An extension statement we do not model (carries the raw node type).
    Unknown(String),
}

impl StatementKind {
    pub fn is_data_node(&self) -> bool {
        matches!(
            self,
            StatementKind::Container
                | StatementKind::Leaf
                | StatementKind::LeafList
                | StatementKind::List
                | StatementKind::Choice
                | StatementKind::Case
                | StatementKind::Anyxml
                | StatementKind::Anydata
                | StatementKind::Action
                | StatementKind::Notification
        )
    }

    pub fn is_schema_body_stmt(&self) -> bool {
        matches!(
            self,
            StatementKind::Container
                | StatementKind::Leaf
                | StatementKind::LeafList
                | StatementKind::List
                | StatementKind::Choice
                | StatementKind::Anyxml
                | StatementKind::Anydata
                | StatementKind::Uses
                | StatementKind::Action
                | StatementKind::Notification
        )
    }
}

impl StatementKind {
    /// Derive the kind from a tree-sitter node type, e.g. `"container_stmt"`.
    pub fn from_node_type(node_type: &str) -> Option<Self> {
        let base = node_type.strip_suffix("_stmt")?;
        use StatementKind as K;
        Some(match base {
            "module" => K::Module,
            "submodule" => K::Submodule,
            "namespace" => K::Namespace,
            "prefix" => K::Prefix,
            "yang_version" => K::YangVersion,
            "import" => K::Import,
            "include" => K::Include,
            "belongs_to" => K::BelongsTo,
            "revision" => K::Revision,
            "revision_date" => K::RevisionDate,
            "organization" => K::Organization,
            "contact" => K::Contact,
            "description" => K::Description,
            "reference" => K::Reference,
            "container" => K::Container,
            "leaf" => K::Leaf,
            "leaf_list" => K::LeafList,
            "list" => K::List,
            "choice" => K::Choice,
            "case" => K::Case,
            "anyxml" => K::Anyxml,
            "anydata" => K::Anydata,
            "uses" => K::Uses,
            "grouping" => K::Grouping,
            "typedef" => K::Typedef,
            "type" => K::Type,
            "identity" => K::Identity,
            "base" => K::Base,
            "augment" => K::Augment,
            "uses_augment" => K::UsesAugment,
            "refine" => K::Refine,
            "deviation" => K::Deviation,
            "deviate_add" => K::DeviateAdd,
            "deviate_delete" => K::DeviateDelete,
            "deviate_replace" => K::DeviateReplace,
            "deviate_not_supported" => K::DeviateNotSupported,
            "rpc" => K::Rpc,
            "action" => K::Action,
            "notification" => K::Notification,
            "input" => K::Input,
            "output" => K::Output,
            "config" => K::Config,
            "mandatory" => K::Mandatory,
            "presence" => K::Presence,
            "default" => K::Default,
            "min_elements" => K::MinElements,
            "max_elements" => K::MaxElements,
            "ordered_by" => K::OrderedBy,
            "status" => K::Status,
            "when" => K::When,
            "if_feature" => K::IfFeature,
            "must" => K::Must,
            "units" => K::Units,
            "fraction_digits" => K::FractionDigits,
            "range" => K::Range,
            "length" => K::Length,
            "pattern" => K::Pattern,
            "enum" => K::Enum,
            "bit" => K::Bit,
            "path" => K::Path,
            "require_instance" => K::RequireInstance,
            "value" => K::Value,
            "position" => K::Position,
            "unique" => K::Unique,
            "key" => K::Key,
            "feature" => K::Feature,
            "extension" => K::Extension,
            "argument" => K::Argument,
            "yin_element" => K::YinElement,
            "error_message" => K::ErrorMessage,
            "error_app_tag" => K::ErrorAppTag,
            "modifier" => K::Modifier,
            _ => K::Unknown(base.to_string()),
        })
    }
}

/// The logical argument of a statement: dequoted and `+`-fragments joined
/// (D4), together with the byte range it occupied in the source.
#[derive(Debug, Clone)]
pub struct Argument {
    pub range: Range<usize>,
    pub logical: String,
}

impl Argument {
    /// The argument as a bare identifier (already dequoted).
    pub fn name(&self) -> &str {
        self.logical.trim()
    }

    /// The argument normalized for path-like use: whitespace and quotes removed.
    pub fn path(&self) -> String {
        let mut out = String::with_capacity(self.logical.len());
        for c in self.logical.chars() {
            if !c.is_whitespace() && c != '"' && c != '\'' {
                out.push(c);
            }
        }
        out
    }
}

/// Where and how a statement terminates in the source.
///
/// Captured at parse time so syntax consumers (folding, formatting,
/// comment-out quick-fixes) can locate the exact terminator without re-scanning
/// the source text — [`Statement::range`] covers the whole grammar node, which
/// may extend past the terminator over inter-statement whitespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatementEnd {
    /// The statement is a leaf ending in `;`. `semi` is the byte span of the
    /// `;` token itself.
    Semicolon { semi: Range<usize> },
    /// The statement carries a `{ … }` body (possibly empty). `open`/`close`
    /// are the byte spans of the two brace tokens; the body content lives
    /// strictly between `open.end` and `close.start`.
    Braces {
        open: Range<usize>,
        close: Range<usize>,
    },
}

impl StatementEnd {
    /// The byte span the statement truly occupies: keyword start .. terminator
    /// end (past the `;`, or past the closing `}`).
    pub fn span(&self, keyword_start: usize) -> Range<usize> {
        let end = match self {
            StatementEnd::Semicolon { semi } => semi.end,
            StatementEnd::Braces { close, .. } => close.end,
        };
        keyword_start..end
    }
}

/// One statement of a YANG document, independent of tree-sitter.
#[derive(Debug, Clone)]
pub struct Statement {
    pub kind: StatementKind,
    /// Whole grammar-node span (keyword .. end of the statement node). The end
    /// may extend past the `;`/`}` over trailing inter-statement whitespace;
    /// use [`Statement::end`] / [`Statement::span`] for the exact terminator.
    pub range: Range<usize>,
    /// Span of the keyword token, when present.
    pub keyword: Option<Range<usize>>,
    pub arg: Option<Argument>,
    /// How the statement terminates (`;` leaf vs `{ … }` block), when the
    /// parse recovered a terminator.
    pub end: Option<StatementEnd>,
    /// Nested statements, in source order.
    pub children: Vec<Statement>,
}

impl Statement {
    /// Direct children of the given kinds.
    pub fn find(&self, kinds: &[StatementKind]) -> Vec<&Statement> {
        self.children
            .iter()
            .filter(|c| kinds.contains(&c.kind))
            .collect()
    }

    pub fn find_one(&self, kind: StatementKind) -> Option<&Statement> {
        self.children.iter().find(|c| c.kind == kind)
    }

    /// Deepest statement whose span contains `byte`.
    pub fn narrowest_at(&self, byte: usize) -> Option<&Statement> {
        if !self.range.contains(&byte) {
            return None;
        }
        // Prefer the deepest child that also contains the byte.
        let mut best = self;
        loop {
            let mut deeper = None;
            for c in &best.children {
                if c.range.contains(&byte) {
                    deeper = Some(c);
                    break;
                }
            }
            match deeper {
                Some(c) => best = c,
                None => break,
            }
        }
        Some(best)
    }

    /// True when this statement has a `{ … }` body (including an empty one).
    pub fn is_block(&self) -> bool {
        matches!(self.end, Some(StatementEnd::Braces { .. }))
    }

    /// Byte span of the block body content, braces excluded: `open.end ..
    /// close.start`. `None` for `;`-terminated (leaf) statements.
    pub fn body(&self) -> Option<Range<usize>> {
        match &self.end {
            Some(StatementEnd::Braces { open, close }) => Some(open.end..close.start),
            _ => None,
        }
    }

    /// The byte span the statement truly occupies, keyword start .. terminator
    /// end (see [`StatementEnd::span`]). Falls back to [`Statement::range`]
    /// when no terminator was recovered.
    pub fn span(&self) -> Range<usize> {
        let start = self.keyword.as_ref().map_or(self.range.start, |k| k.start);
        self.end
            .as_ref()
            .map(|e| e.span(start))
            .unwrap_or_else(|| self.range.clone())
    }

    /// Pre-order (depth-first) iteration over this statement and all of its
    /// descendants, in source order.
    pub fn preorder(&self) -> impl Iterator<Item = &Statement> {
        let mut stack = vec![self];
        std::iter::from_fn(move || {
            let next = stack.pop()?;
            stack.extend(next.children.iter().rev());
            Some(next)
        })
    }
}

/// A source comment: a `//` line comment or a `/* … */` block comment.
///
/// The statement tree models only statements ([D2]); comments live *between*
/// statements (and inside block bodies), so they are exposed separately as a
/// document-ordered list via [`Repository::comments`]. Both the byte `range`
/// (including the `//` / `/* … */` markers) and the raw `text` are provided so
/// format, comment-out quick-fixes and highlight can preserve or re-indent
/// them verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    /// Byte span of the whole comment, markers included.
    pub range: Range<usize>,
    /// Whether this is a `//` line comment or a `/* … */` block comment.
    pub kind: CommentKind,
    /// The raw comment text, markers included.
    pub text: String,
}

/// Whether a [`Comment`] is a `//` line comment or a `/* … */` block comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentKind {
    /// `//` to end of line.
    Line,
    /// `/* … */`, which may span several lines.
    Block,
}

/// A category for one raw lexical token of the grammar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TokenKind {
    /// A `//` line comment or `/* … */` block comment (same leaves as [`Comment`]).
    Comment,
    /// A statement keyword (e.g. `container`, `leaf`, `import`).
    Keyword,
    /// An identifier (module/prefix/node names, and parts of `prefix:name` refs).
    Identifier,
    /// A quoted string run (`"…"` or `'…'`); range includes the quotes.
    String,
    /// An unquoted numeric literal (integer or decimal).
    Number,
    /// `true` / `false`.
    Boolean,
    /// The `+` string-concatenation operator.
    Operator,
    /// Any other leaf (punctuation like `;` `{` `}` `:` `/`, dates, …).
    Other,
}

impl TokenKind {
    pub fn as_str(self) -> &'static str {
        use TokenKind::*;
        match self {
            Comment => "comment",
            Keyword => "keyword",
            Identifier => "identifier",
            String => "string",
            Number => "number",
            Boolean => "boolean",
            Operator => "operator",
            Other => "other",
        }
    }
}

/// One raw lexical token of the grammar, in source order.
///
/// The grammar's CST leaves that the [`Statement`] tree deliberately drops:
/// keywords, identifiers, quoted-string runs, numeric literals, `true`/`false`,
/// the `+` concatenation operator, comments, and punctuation. See
/// [`Repository::tokens`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    /// Byte span of the token in the document.
    pub range: Range<usize>,
    /// The token's raw text (quoted-string ranges include the quotes).
    pub text: String,
}

/// Result of parsing one source document.
pub struct ParsedDoc {
    pub text: Text,
    /// Root module/submodule statement, if the document is a YANG document.
    pub root: Option<Statement>,
    /// Comments in source order (the statement tree does not model them).
    pub comments: Vec<Comment>,
    /// Raw lexical tokens in source order (superset of [`Comment`]s).
    pub tokens: Vec<Token>,
    /// Syntax problems recovered by tree-sitter (never fatal).
    pub parse_errors: Vec<ParseError>,
    /// True when the CST carried no `ERROR`/`MISSING` node. Always available,
    /// including in [`ParseMode::HeaderOnly`] where `parse_errors` is not
    /// collected (it is exactly `parse_errors.is_empty()` elsewhere).
    pub parse_ok: bool,
    /// Names extracted by a [`ParseMode::Summary`] parse (`None` in every
    /// other mode): the root's direct top-level schema-body children.
    pub(crate) summary: Option<SummaryScan>,
}

/// Names of a module/submodule root's direct top-level schema-body children,
/// collected by a [`ParseMode::Summary`] parse without building any deeper
/// statement. See [`crate::summary::ModuleSummary`].
#[derive(Debug, Clone, Default)]
pub(crate) struct SummaryScan {
    /// Top-level data node names (`container`/`leaf`/`leaf-list`/`list`/
    /// `anyxml`/`anydata`), in source order.
    pub(crate) top_data: Vec<String>,
    /// Top-level `rpc` names, in source order.
    pub(crate) rpcs: Vec<String>,
    /// Top-level `notification` names, in source order.
    pub(crate) notifications: Vec<String>,
    /// Top-level `identity` declarations as `(name, base argument)`, in source
    /// order. The base is still the raw argument (a prefix/bare name); the
    /// summary resolves it against the declaring file's prefix scope.
    pub(crate) identities: Vec<(String, Option<String>)>,
}

/// A recovered syntax error.
#[derive(Debug, Clone)]
pub struct ParseError {
    pub range: Range<usize>,
    pub message: String,
}

/// How much of a document a parse extracts.
///
/// The catalog path only needs the header facts (`extract_header`), so it
/// parses in [`ParseMode::HeaderOnly`] and never pays for the full statement
/// tree, the token/comment streams, or the quoted-fragment recovery that only
/// token consumers need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParseMode {
    /// Full extraction: statement tree, comments, tokens, parse errors.
    Full,
    /// Text-light: full statement tree minus the prose-only statements, and
    /// tokens without their quoted-string runs. No fragment recovery.
    Light,
    /// Catalog header only: the module/submodule root plus the header
    /// statements `extract_header` reads (name, prefix, namespace,
    /// belongs-to, imports with revision-date, includes, revision). No
    /// comments, tokens, or parse errors, and no fragment recovery.
    HeaderOnly,
    /// Module summary: the [`ParseMode::HeaderOnly`] root, plus the names of
    /// the root's direct top-level schema-body children — top-level data nodes
    /// (`container`/`leaf`/`leaf-list`/`list`/`anyxml`/`anydata`) and
    /// top-level `rpc`/`notification`. No comments, tokens, parse errors or
    /// deeper statements, and no fragment recovery.
    Summary,
}

pub(crate) fn parse(source: String) -> ParsedDoc {
    parse_with(source, ParseMode::Full)
}

/// Parse with the light option: prose-only statements are dropped.
pub(crate) fn parse_opt(source: String, light: bool) -> ParsedDoc {
    parse_with(
        source,
        if light {
            ParseMode::Light
        } else {
            ParseMode::Full
        },
    )
}

/// Parse one document in `mode`.
pub(crate) fn parse_with(source: String, mode: ParseMode) -> ParsedDoc {
    crate::hand::parser::parse_document(source, mode)
}

/// The logical value of an argument: RFC 7950 §6.1.3 string processing.
///
/// `raw` is the argument's source text (one unquoted word, or quoted fragments
/// joined by `+`) and `column` is the character column of its first character.
///
/// Double-quoted strings are folded the way pyang folds them, which is the
/// reference behaviour the corpus is checked against: trailing whitespace before
/// a line break is dropped, the line break is kept, and the next line's
/// indentation is stripped up to and including the column of the opening quote
/// (excess indentation survives as spaces, tabs counting eight). A whitespace-only
/// line is kept as written. `\n`, `\t`, `\"` and `\\` are escapes; any other
/// backslash sequence is kept verbatim, because vendor modules rely on it.
/// Single-quoted strings are copied verbatim, and `+` joins fragments.
pub(crate) fn logical_argument(raw: &str, column: usize) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0usize;
    let mut col = column;

    loop {
        skip_ignorable(&chars, &mut i, &mut col);
        if i >= chars.len() {
            break;
        }
        match chars[i] {
            '"' => fold_double_quoted(&chars, &mut i, &mut col, &mut out),
            '\'' => copy_single_quoted(&chars, &mut i, &mut col, &mut out),
            _ => copy_unquoted(&chars, &mut i, &mut col, &mut out),
        }
        skip_ignorable(&chars, &mut i, &mut col);
        if i < chars.len() && chars[i] == '+' {
            i += 1;
            col += 1;
        } else {
            break;
        }
    }
    out
}

/// Skip whitespace and comments between fragments.
fn skip_ignorable(chars: &[char], i: &mut usize, col: &mut usize) {
    while *i < chars.len() {
        if chars[*i] == '/' && *i + 1 < chars.len() && chars[*i + 1] == '/' {
            while *i < chars.len() && chars[*i] != '\n' {
                *i += 1;
                *col += 1;
            }
        } else if chars[*i] == '/' && *i + 1 < chars.len() && chars[*i + 1] == '*' {
            *i += 2;
            *col += 2;
            while *i < chars.len() {
                if chars[*i] == '*' && *i + 1 < chars.len() && chars[*i + 1] == '/' {
                    *i += 2;
                    *col += 2;
                    break;
                }
                if chars[*i] == '\n' {
                    *col = 0;
                } else {
                    *col += 1;
                }
                *i += 1;
            }
        } else if chars[*i].is_whitespace() {
            if chars[*i] == '\n' {
                *col = 0;
            } else {
                *col += 1;
            }
            *i += 1;
        } else {
            break;
        }
    }
}

fn copy_single_quoted(chars: &[char], i: &mut usize, col: &mut usize, out: &mut String) {
    *i += 1;
    *col += 1;
    while *i < chars.len() {
        let c = chars[*i];
        if c == '\'' {
            *i += 1;
            *col += 1;
            return;
        }
        if c == '\n' {
            *col = 0;
        } else {
            *col += 1;
        }
        out.push(c);
        *i += 1;
    }
}

fn copy_unquoted(chars: &[char], i: &mut usize, col: &mut usize, out: &mut String) {
    while *i < chars.len() {
        let c = chars[*i];
        let comment = c == '/' && *i + 1 < chars.len() && matches!(chars[*i + 1], '/' | '*');
        if c.is_whitespace() || matches!(c, ';' | '{' | '}' | '"' | '\'') || comment {
            return;
        }
        out.push(c);
        *i += 1;
        *col += 1;
    }
}

/// Fold one double-quoted run (the opening quote is at `chars[*i]`, column
/// `*col`), appending the logical text to `out`.
fn fold_double_quoted(chars: &[char], i: &mut usize, col: &mut usize, out: &mut String) {
    let indent_pos = *col;
    *i += 1;
    *col += 1;
    let mut start = *i;
    loop {
        if *i >= chars.len() {
            out.extend(chars[start..].iter());
            return;
        }
        let c = chars[*i];
        if c == '"' {
            out.extend(chars[start..*i].iter());
            *i += 1;
            *col += 1;
            return;
        }
        if c == '\\' {
            let special = chars.get(*i + 1).and_then(|e| match e {
                'n' => Some('\n'),
                't' => Some('\t'),
                '"' => Some('"'),
                '\\' => Some('\\'),
                _ => None,
            });
            if let Some(special) = special {
                out.extend(chars[start..*i].iter());
                out.push(special);
                *i += 2;
                *col += 2;
                start = *i;
                continue;
            }
            // Unknown escape: keep the backslash verbatim (lenient mode).
            *i += 1;
            *col += 1;
            continue;
        }
        if c == '\n' {
            // Strip trailing whitespace, keep the line break.
            let mut j = *i;
            while j > start && chars[j - 1].is_whitespace() {
                j -= 1;
            }
            out.extend(chars[start..j].iter());
            out.push('\n');
            *i += 1;
            *col = 0;
            let line_start = *i;
            let mut indent = 0usize;
            while *i < chars.len()
                && chars[*i].is_whitespace()
                && chars[*i] != '\n'
                && indent <= indent_pos
            {
                indent += if chars[*i] == '\t' { 8 } else { 1 };
                *i += 1;
            }
            if *i >= chars.len() || chars[*i] == '\n' {
                // Whitespace-only line (or end of input): pyang restarts the
                // scan at the line start, so the line goes through the normal
                // line-break handling below.
                *i = line_start;
                *col = 0;
            } else if indent > indent_pos + 1 {
                for _ in 0..(indent - indent_pos - 1) {
                    out.push(' ');
                }
                *col = indent;
            } else {
                *col = indent;
            }
            start = *i;
            continue;
        }
        *i += 1;
        *col += 1;
    }
}

pub(crate) const RESERVED_ARG_WORDS: &[&str] = &[
    "add",
    "current",
    "delete",
    "deprecated",
    "invert-match",
    "max",
    "min",
    "not-supported",
    "obsolete",
    "replace",
    "system",
    "unbounded",
    "user",
];

/// A token hit by a caret query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenSpot {
    /// The caret is over (or inside the span of) a statement keyword.
    Keyword,
    /// The caret is inside a statement argument.
    Argument,
    /// The caret is inside some other token of the statement.
    Other,
}

impl TokenSpot {
    pub fn of(stmt: &Statement, byte: usize) -> (TokenSpot, &Statement) {
        let s = stmt.narrowest_at(byte).unwrap_or(stmt);
        let spot = if s
            .keyword
            .as_ref()
            .map(|r| r.contains(&byte))
            .unwrap_or(false)
        {
            TokenSpot::Keyword
        } else if s
            .arg
            .as_ref()
            .map(|a| a.range.contains(&byte))
            .unwrap_or(false)
        {
            TokenSpot::Argument
        } else {
            TokenSpot::Other
        };
        (spot, s)
    }
}

#[cfg(test)]
mod tests {
    use super::{TokenKind, logical_argument, parse};

    #[test]
    fn logical_argument_unquoted_identifier() {
        assert_eq!(logical_argument("hostname", 0), "hostname");
    }

    #[test]
    fn logical_argument_strips_quotes() {
        assert_eq!(logical_argument("\"urn:simple\"", 0), "urn:simple");
        assert_eq!(logical_argument("'urn:single'", 0), "urn:single");
    }

    /// Arguments may be split across `+`-concatenated quoted fragments; the
    /// logical argument is the joined text.
    #[test]
    fn logical_argument_joins_concatenated_fragments() {
        assert_eq!(logical_argument("\"/a:b\" + \"/c:d\"", 0), "/a:b/c:d");
        assert_eq!(logical_argument("\"abc\"+\"def\"", 0), "abcdef");
    }

    #[test]
    fn tokens_include_every_concatenated_quoted_fragment() {
        // The grammar lexes the *leading* fragment of a concatenated quoted
        // argument as a hidden token (namespace's first URI piece), so the
        // CST-leaf walk alone misses it. parse() must still surface each
        // quoted run as a String and the `+` as an Operator (regression).
        let p = parse("module n { namespace \"urn:base/\" + \"urn:more\"; }\n".to_string());
        let text: Vec<String> = p
            .tokens
            .iter()
            .filter(|t| matches!(t.kind, TokenKind::String | TokenKind::Operator))
            .map(|t| t.text.clone())
            .collect();
        assert!(
            text.iter().any(|t| t == "\"urn:base/\""),
            "leading fragment missing: {text:?}"
        );
        assert!(
            text.iter().any(|t| t == "\"urn:more\""),
            "trailing fragment missing: {text:?}"
        );
        assert!(
            text.iter().any(|t| t == "+"),
            "concatenation operator missing: {text:?}"
        );
    }

    /// RFC 7950 §6.1.3 folding, checked against pyang: a multi-line
    /// double-quoted string strips the next line's indentation up to the
    /// column of its opening quote, keeps the line break, drops trailing
    /// whitespace and keeps a blank line as written.
    #[test]
    fn logical_argument_folds_multi_line_strings_like_pyang() {
        // The quote sits at column 14 (`  description "`).
        assert_eq!(
            logical_argument("\"alpha\n               beta\"", 14),
            "alpha\nbeta"
        );
        assert_eq!(
            logical_argument("\"alpha\n         beta\"", 14),
            "alpha\nbeta"
        );
        assert_eq!(
            logical_argument("\"alpha\n\n               beta\"", 14),
            "alpha\n\nbeta"
        );
        // Trailing whitespace before the line break is dropped.
        assert_eq!(
            logical_argument("\"alpha   \n               beta\"", 14),
            "alpha\nbeta"
        );
        // Tabs count eight columns; the excess survives as spaces.
        assert_eq!(logical_argument("\"alpha\n\t\tbeta\"", 14), "alpha\n beta");
        // Single-quoted strings are never folded.
        assert_eq!(
            logical_argument("'alpha\n               beta'", 14),
            "alpha\n               beta"
        );
        // Each concatenated fragment folds by its own opening quote column.
        assert_eq!(
            logical_argument("\"alpha\n  beta\" + \"gamma\n  delta\"", 14),
            "alpha\nbetagamma\ndelta"
        );
    }

    #[test]
    fn logical_argument_keeps_plus_inside_quotes() {
        assert_eq!(logical_argument("\"C++ rocks\"", 0), "C++ rocks");
    }

    /// RFC 7950 §6.1.3: single-quoted strings perform no escape processing, so
    /// a backslash is an ordinary character and must be preserved (as in the
    /// regexes of ietf `pattern` statements).
    #[test]
    fn logical_argument_single_quoted_keeps_backslash() {
        assert_eq!(logical_argument(r"'a\.b'", 0), r"a\.b");
        assert_eq!(logical_argument(r"'\d+'", 0), r"\d+");
    }

    #[test]
    fn logical_argument_single_quoted_backslash_n_is_literal() {
        // `\n` in a single-quoted string is two literal characters, not a newline.
        assert_eq!(logical_argument(r"'a\nb'", 0), r"a\nb");
    }

    #[test]
    fn logical_argument_double_quoted_processes_escapes() {
        // Double-quoted strings recognize \n \t \" \\ (RFC 7950 §6.1.3).
        assert_eq!(
            logical_argument("\"a\\nb\\t\\\"c\\\\d\"", 0),
            "a\nb\t\"c\\d"
        );
    }

    /// Escape handling is per fragment: `+`-concatenated pieces keep their own
    /// quoting style.
    #[test]
    fn logical_argument_escape_style_is_per_fragment() {
        assert_eq!(logical_argument("'a\\b' + \"c\\nd\"", 0), "a\\bc\nd");
    }
}
