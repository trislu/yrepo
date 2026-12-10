//! Scanner for YANG source: a flat lexeme stream with byte ranges (D21).
//!
//! The scanner knows nothing about statements or keywords. It emits words,
//! quoted strings, comments and the five punctuation characters, and the
//! statement parser decides what a word *is* (keyword, identifier, number,
//! boolean, bare argument). Keeping the keyword table out of the scanner is
//! what lets the parser drive recovery token by token.
//!
//! Two differences from the tree-sitter leaf stream are deliberate, and both
//! are defects of the grammar path that this rewrite removes
//! (`docs/vendor-extensions.md` §2.2):
//!
//! - **No whitespace lexemes.** The grammar emits layout-dependent space and
//!   newline leaves inside some bodies — `leaf a { type string; }` yields a
//!   `" "` leaf where the same body written on separate lines yields none.
//!   They carry no colour and no meaning.
//! - **`+` is an operator only between quoted fragments.** Inside a bare
//!   argument it is part of the word (`enum n+1`), where the tree-sitter path's
//!   fragment augmentation *also* invents an overlapping operator token and
//!   appends it out of order.
//!
//! `:` stays inside a word (`00:00:15.0`, `yang:date-and-time`). Splitting a
//! prefixed name into `prefix` / `:` / `local` is the parser's job, because
//! only the parser knows whether the argument is a name reference or a bare
//! value.

use std::ops::Range;

use crate::syntax::TokenKind;

/// One scanned source unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lexeme {
    /// A `//` line comment or a `/* … */` block comment, markers included.
    Comment,
    /// A quoted string, quotes included and never split.
    String,
    /// A run of unquoted characters: keyword, identifier, number, bare value.
    Word,
    /// `;`
    Semicolon,
    /// `{`
    OpenBrace,
    /// `}`
    CloseBrace,
    /// `:` standing on its own (a prefixed name written with a space: `a : b`).
    Colon,
    /// The `+` string-concatenation operator, between two quoted fragments.
    Plus,
}

/// A scanned lexeme with its byte range in the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Lexed {
    pub(crate) kind: Lexeme,
    pub(crate) range: Range<usize>,
}

/// Scan `source` into lexemes, in source order.
///
/// Whitespace is skipped. An unterminated string or block comment runs to the
/// end of the source: the parser reports it, the scanner never fails.
pub(crate) fn scan(source: &str) -> Vec<Lexed> {
    let bytes = source.as_bytes();
    let mut out: Vec<Lexed> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let c = source[i..].chars().next().expect("in bounds");
        match c {
            c if c.is_whitespace() => i += c.len_utf8(),
            '/' if bytes.get(i + 1) == Some(&b'/') => {
                let start = i;
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                out.push(Lexed {
                    kind: Lexeme::Comment,
                    range: start..i,
                });
            }
            '/' if bytes.get(i + 1) == Some(&b'*') => {
                let start = i;
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = if i + 1 < bytes.len() {
                    i + 2
                } else {
                    bytes.len()
                };
                out.push(Lexed {
                    kind: Lexeme::Comment,
                    range: start..i,
                });
            }
            '"' => {
                let start = i;
                i += 1;
                while i < bytes.len() {
                    match bytes[i] {
                        b'\\' => i = (i + 2).min(bytes.len()),
                        b'"' => {
                            i += 1;
                            break;
                        }
                        _ => i += 1,
                    }
                }
                out.push(Lexed {
                    kind: Lexeme::String,
                    range: start..i,
                });
            }
            '\'' => {
                let start = i;
                i += 1;
                while i < bytes.len() && bytes[i] != b'\'' {
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
                out.push(Lexed {
                    kind: Lexeme::String,
                    range: start..i,
                });
            }
            ';' => {
                out.push(Lexed {
                    kind: Lexeme::Semicolon,
                    range: i..i + 1,
                });
                i += 1;
            }
            '{' => {
                out.push(Lexed {
                    kind: Lexeme::OpenBrace,
                    range: i..i + 1,
                });
                i += 1;
            }
            '}' => {
                out.push(Lexed {
                    kind: Lexeme::CloseBrace,
                    range: i..i + 1,
                });
                i += 1;
            }
            ':' => {
                out.push(Lexed {
                    kind: Lexeme::Colon,
                    range: i..i + 1,
                });
                i += 1;
            }
            '+' if matches!(out.last(), Some(l) if l.kind == Lexeme::String) => {
                out.push(Lexed {
                    kind: Lexeme::Plus,
                    range: i..i + 1,
                });
                i += 1;
            }
            _ => {
                let start = i;
                while i < bytes.len() {
                    let ch = source[i..].chars().next().expect("in bounds");
                    if ch.is_whitespace() || matches!(ch, '"' | '\'' | ';' | '{' | '}') {
                        break;
                    }
                    i += ch.len_utf8();
                }
                out.push(Lexed {
                    kind: Lexeme::Word,
                    range: start..i,
                });
            }
        }
    }
    out
}

/// Classify a word for the token stream: number, identifier, or other.
///
/// This is the scanner's half of [`crate::syntax::TokenKind`]. Two promotions
/// stay with the parser because they need the statement context: a statement
/// keyword becomes `Keyword` at a head, and `true`/`false` becomes `Boolean`
/// only where the statement's argument form is a boolean (`config true`); as a
/// bare value it is an identifier (`default true`).
pub(crate) fn classify(word: &str) -> TokenKind {
    if is_number(word) {
        TokenKind::Number
    } else if is_identifier(word) {
        TokenKind::Identifier
    } else {
        TokenKind::Other
    }
}

/// `[+-]?[0-9]+(\.[0-9]+)?`, the numeric literal forms the token stream needs.
fn is_number(word: &str) -> bool {
    let rest = word.strip_prefix(['+', '-']).unwrap_or(word);
    let (int, frac) = match rest.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (rest, None),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    digits(int)
        && match frac {
            Some(f) => digits(f),
            None => true,
        }
}

/// A YANG identifier: `[A-Za-z_][A-Za-z0-9_.-]*`.
fn is_identifier(word: &str) -> bool {
    let mut chars = word.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(source: &str) -> Vec<Lexeme> {
        scan(source).into_iter().map(|l| l.kind).collect()
    }

    fn texts(source: &str) -> Vec<String> {
        scan(source)
            .into_iter()
            .map(|l| source[l.range].to_string())
            .collect()
    }

    #[test]
    fn scans_a_header() {
        let src = "module m { namespace \"urn:m\"; prefix m; }";
        assert_eq!(
            kinds(src),
            vec![
                Lexeme::Word,
                Lexeme::Word,
                Lexeme::OpenBrace,
                Lexeme::Word,
                Lexeme::String,
                Lexeme::Semicolon,
                Lexeme::Word,
                Lexeme::Word,
                Lexeme::Semicolon,
                Lexeme::CloseBrace,
            ]
        );
    }

    #[test]
    fn skips_whitespace_and_keeps_comments() {
        let src = "a  // line\n /* block \n */ b";
        assert_eq!(
            texts(src),
            vec![
                "a".to_string(),
                "// line".to_string(),
                "/* block \n */".to_string(),
                "b".to_string()
            ]
        );
    }

    #[test]
    fn double_quoted_string_is_monolithic_across_lines() {
        let src = "must \"a\n   b\";";
        assert_eq!(texts(src)[1], "\"a\n   b\"");
        assert_eq!(kinds(src)[1], Lexeme::String);
    }

    #[test]
    fn escaped_quote_does_not_close_a_double_quoted_string() {
        let src = "d \"a\\\"b\";";
        let lexemes = scan(src);
        assert_eq!(lexemes[1].kind, Lexeme::String);
        // `"a\"b"` is six bytes: the escaped quote stays inside the string.
        assert_eq!(&src[lexemes[1].range.clone()], "\"a\\\"b\"");
    }

    #[test]
    fn single_quoted_string_keeps_backslash() {
        let src = r"d 'a\nb';";
        assert_eq!(texts(src)[1], r"'a\nb'");
    }

    #[test]
    fn plus_is_operator_only_between_quoted_fragments() {
        assert_eq!(
            kinds("\"a\" + \"b\""),
            vec![Lexeme::String, Lexeme::Plus, Lexeme::String]
        );
        // A bare argument keeps `+` inside the word.
        assert_eq!(kinds("enum n+1"), vec![Lexeme::Word, Lexeme::Word]);
        assert_eq!(texts("enum n+1")[1], "n+1");
    }

    #[test]
    fn colon_and_slash_stay_inside_words() {
        assert_eq!(texts("default 00:00:15.0;")[1], "00:00:15.0");
        assert_eq!(texts("units Mb/s;")[1], "Mb/s");
        assert_eq!(texts("units m^-X;")[1], "m^-X");
        assert_eq!(texts("type yang:date-and-time;")[1], "yang:date-and-time");
    }

    #[test]
    fn unterminated_string_and_comment_run_to_end() {
        assert_eq!(kinds("d \"abc"), vec![Lexeme::Word, Lexeme::String]);
        assert_eq!(kinds("/* abc"), vec![Lexeme::Comment]);
    }

    #[test]
    fn classifies_words_like_the_token_stream() {
        // Booleans are contextual (`config true`); as a bare word `true` is an
        // identifier, as in `default true`.
        assert_eq!(classify("true"), TokenKind::Identifier);
        assert_eq!(classify("1.1"), TokenKind::Number);
        assert_eq!(classify("2"), TokenKind::Number);
        assert_eq!(classify("-3"), TokenKind::Number);
        assert_eq!(classify("ietf-yang-types"), TokenKind::Identifier);
        assert_eq!(classify("uint16"), TokenKind::Identifier);
        // Bare values that the grammar also refuses to call identifiers.
        assert_eq!(classify("00:00:15.0"), TokenKind::Other);
        assert_eq!(classify("2013-07-15"), TokenKind::Other);
        assert_eq!(classify("n+1"), TokenKind::Other);
        assert_eq!(classify("Mb/s"), TokenKind::Other);
        assert_eq!(classify("m^-X"), TokenKind::Other);
    }

    /// The two deliberate differences from the tree-sitter leaf stream: no
    /// whitespace lexemes, and no `+` invented inside a bare argument.
    #[test]
    fn no_whitespace_and_no_invented_operator() {
        let src = "leaf a { type string; }\nenum n+1;";
        for lexed in scan(src) {
            let text = &src[lexed.range.clone()];
            assert!(!text.trim().is_empty(), "whitespace lexeme at {lexed:?}");
            assert_ne!(lexed.kind, Lexeme::Plus, "invented operator at {lexed:?}");
        }
    }
}
