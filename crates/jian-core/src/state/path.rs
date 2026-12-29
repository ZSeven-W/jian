//! Parser for state paths like `$state.count` / `$app.user.name` / `$route.params.id`.
//!
//! Grammar (informal):
//!   Path   ::= ScopeRef ('.' Segment | '[' IndexOrKey ']')*
//!   Segment ::= Identifier | Index | QuotedKey | BareKey
//!
//! Returns a `StatePath` with scope + vector of segments.

use super::scope::Scope;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Key(String),
    Index(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatePath {
    pub scope: Scope,
    pub segments: Vec<Segment>,
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum PathError {
    #[error("path does not start with `$`: `{0}`")]
    MissingDollar(String),
    #[error("unknown scope prefix: `{0}`")]
    UnknownScope(String),
    #[error("unexpected end of path")]
    UnexpectedEnd,
    #[error("unmatched bracket in `{0}`")]
    UnmatchedBracket(String),
    #[error("missing path separator after `]` in `{0}`")]
    MissingSeparator(String),
    #[error("empty segment")]
    EmptySegment,
    #[error("trailing dot in `{0}`")]
    TrailingDot(String),
    #[error("invalid array index in `{0}`")]
    InvalidIndex(String),
    #[error("array index overflow in `{0}`")]
    IndexOverflow(String),
    #[error("unclosed quoted key in `{0}`")]
    UnclosedQuote(String),
    #[error("write target requires a named first key")]
    MissingWriteKey,
    #[error("write target cannot start with an array index")]
    IndexedWriteRoot,
    #[error("{} is read-only", .0.as_prefix())]
    ReadOnlyScope(Scope),
}

impl StatePath {
    pub fn parse(src: &str) -> Result<Self, PathError> {
        if !src.starts_with('$') {
            return Err(PathError::MissingDollar(src.to_owned()));
        }

        // Find end of scope prefix: first '.' or '[' or end.
        let prefix_end = src.find(['.', '[']).unwrap_or(src.len());
        let prefix = &src[..prefix_end];
        let scope = Scope::parse_prefix(prefix)
            .ok_or_else(|| PathError::UnknownScope(prefix.to_owned()))?;

        let mut segments = Vec::new();
        let mut rest = &src[prefix_end..];
        while !rest.is_empty() {
            if let Some(stripped) = rest.strip_prefix('.') {
                if stripped.is_empty() {
                    return Err(PathError::TrailingDot(src.to_owned()));
                }
                if stripped.starts_with('.') || stripped.starts_with(']') {
                    return Err(PathError::EmptySegment);
                }
                rest = stripped;
            }
            if let Some(stripped) = rest.strip_prefix('[') {
                let trimmed_start = stripped.len() - stripped.trim_start().len();
                let quote_char = match stripped.as_bytes().get(trimmed_start).copied() {
                    Some(b'"') => Some('"'),
                    Some(b'\'') => Some('\''),
                    _ => None,
                };
                let mut quote_open = false;
                let mut escaped = false;
                let mut end = None;
                for (idx, ch) in stripped.char_indices() {
                    if let Some(quote) = quote_char {
                        if idx < trimmed_start {
                            continue;
                        }
                        if idx == trimmed_start {
                            quote_open = true;
                            continue;
                        }
                        if quote_open {
                            if escaped {
                                escaped = false;
                            } else if ch == '\\' {
                                escaped = true;
                            } else if ch == quote {
                                quote_open = false;
                            }
                            continue;
                        }
                    }
                    if ch == ']' {
                        end = Some(idx);
                        break;
                    }
                }
                let Some(end) = end else {
                    if quote_open {
                        return Err(PathError::UnclosedQuote(src.to_owned()));
                    }
                    return Err(PathError::UnmatchedBracket(src.to_owned()));
                };
                let inside = &stripped[..end];
                let trimmed = inside.trim();
                if trimmed.is_empty() {
                    return Err(PathError::EmptySegment);
                }
                let double_quoted =
                    trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"');
                let single_quoted =
                    trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'');
                if double_quoted || single_quoted {
                    let quote = trimmed.chars().next().expect("quoted char");
                    let inner = &trimmed[1..trimmed.len() - 1];
                    segments.push(Segment::Key(unescape_quoted(inner, quote)));
                } else if trimmed.starts_with('"')
                    || trimmed.starts_with('\'')
                    || trimmed.ends_with('"')
                    || trimmed.ends_with('\'')
                {
                    return Err(PathError::UnclosedQuote(src.to_owned()));
                } else if let Some(rest) = trimmed.strip_prefix('-') {
                    if rest.chars().all(|c| c.is_ascii_digit()) {
                        return Err(PathError::InvalidIndex(src.to_owned()));
                    }
                    segments.push(Segment::Key(trimmed.to_owned()));
                } else if trimmed.chars().all(|c| c.is_ascii_digit()) {
                    let index = trimmed
                        .parse::<usize>()
                        .map_err(|_| PathError::IndexOverflow(src.to_owned()))?;
                    segments.push(Segment::Index(index));
                } else {
                    // Preserve legacy bare-key bracket syntax such as
                    // `$app.map[en]` / non-numeric identifiers.
                    segments.push(Segment::Key(trimmed.to_owned()));
                }
                rest = &stripped[end + 1..];
                if rest.starts_with(']') {
                    return Err(PathError::UnmatchedBracket(src.to_owned()));
                }
                if !rest.is_empty() && !rest.starts_with('.') && !rest.starts_with('[') {
                    return Err(PathError::MissingSeparator(src.to_owned()));
                }
                continue;
            }
            let next = rest.find(['.', '[']).unwrap_or(rest.len());
            if next == 0 {
                return Err(PathError::UnmatchedBracket(src.to_owned()));
            }
            let segment = &rest[..next];
            if segment.contains(']') {
                return Err(PathError::UnmatchedBracket(src.to_owned()));
            }
            segments.push(Segment::Key(segment.to_owned()));
            rest = &rest[next..];
        }

        Ok(StatePath { scope, segments })
    }

    /// Shared syntax + writability check used by action execution and by the
    /// offline semantic checker. Context availability (`$page`/`$self`)
    /// is checked at execution time when the active page/node is known.
    pub fn check_writable(&self) -> Result<(), PathError> {
        match self.scope {
            Scope::Route | Scope::Storage | Scope::Viewport => {
                return Err(PathError::ReadOnlyScope(self.scope));
            }
            _ => {}
        }
        if self.segments.is_empty() {
            return Err(PathError::MissingWriteKey);
        }
        match self.segments.first() {
            Some(Segment::Key(_)) => Ok(()),
            Some(Segment::Index(_)) => Err(PathError::IndexedWriteRoot),
            None => Err(PathError::MissingWriteKey),
        }
    }
}

fn unescape_quoted(inner: &str, quote: char) -> String {
    let mut output = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                if next == quote || next == '\\' {
                    output.push(next);
                } else {
                    output.push('\\');
                    output.push(next);
                }
            } else {
                output.push('\\');
            }
        } else {
            output.push(ch);
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_only() {
        let p = StatePath::parse("$app").unwrap();
        assert_eq!(p.scope, Scope::App);
        assert!(p.segments.is_empty());
    }

    #[test]
    fn simple_dotted() {
        let p = StatePath::parse("$app.user.name").unwrap();
        assert_eq!(p.scope, Scope::App);
        assert_eq!(
            p.segments,
            vec![Segment::Key("user".into()), Segment::Key("name".into())]
        );
    }

    #[test]
    fn indexed_access() {
        let p = StatePath::parse("$app.items[0].title").unwrap();
        assert_eq!(
            p.segments,
            vec![
                Segment::Key("items".into()),
                Segment::Index(0),
                Segment::Key("title".into()),
            ]
        );
    }

    #[test]
    fn bracket_quoted_key() {
        let p = StatePath::parse(r#"$app.map["weird-key"]"#).unwrap();
        assert_eq!(
            p.segments,
            vec![Segment::Key("map".into()), Segment::Key("weird-key".into()),]
        );
    }

    #[test]
    fn bracket_quoted_numeric_key_is_not_index() {
        let p = StatePath::parse(r#"$app.map["123"]"#).unwrap();
        assert_eq!(
            p.segments,
            vec![Segment::Key("map".into()), Segment::Key("123".into())]
        );
    }

    #[test]
    fn invalid_indices_and_syntax_are_rejected() {
        assert!(matches!(
            StatePath::parse("$app.items[-1].ok"),
            Err(PathError::InvalidIndex(_))
        ));
        assert!(matches!(
            StatePath::parse("$app.items[999999999999999999999999999].ok"),
            Err(PathError::IndexOverflow(_))
        ));
        assert!(matches!(
            StatePath::parse("$app.items[].ok"),
            Err(PathError::EmptySegment)
        ));
        assert!(matches!(
            StatePath::parse("$app.profile."),
            Err(PathError::TrailingDot(_))
        ));
        assert!(matches!(
            StatePath::parse("$app..name"),
            Err(PathError::EmptySegment)
        ));
        assert!(matches!(
            StatePath::parse("$app.items[0"),
            Err(PathError::UnmatchedBracket(_))
        ));
    }

    #[test]
    fn write_checks_require_named_root_and_writable_scope() {
        assert!(StatePath::parse("$app.profile.name")
            .unwrap()
            .check_writable()
            .is_ok());
        assert!(matches!(
            StatePath::parse("$app").unwrap().check_writable(),
            Err(PathError::MissingWriteKey)
        ));
        assert!(matches!(
            StatePath::parse("$route.path").unwrap().check_writable(),
            Err(PathError::ReadOnlyScope(Scope::Route))
        ));
        assert!(matches!(
            StatePath::parse("$storage.answer")
                .unwrap()
                .check_writable(),
            Err(PathError::ReadOnlyScope(Scope::Storage))
        ));
        assert!(matches!(
            StatePath::parse("$viewport.width")
                .unwrap()
                .check_writable(),
            Err(PathError::ReadOnlyScope(Scope::Viewport))
        ));
    }

    #[test]
    fn state_alias_uses_app() {
        let path = StatePath::parse("$state.count").unwrap();
        assert_eq!(path.scope, Scope::App);
        assert_eq!(path.segments, vec![Segment::Key("count".into())]);
    }

    #[test]
    fn bracket_scanning_respects_quotes_and_escapes() {
        let p = StatePath::parse(r#"$app.obj["a]b"]"#).unwrap();
        assert_eq!(
            p.segments,
            vec![Segment::Key("obj".into()), Segment::Key("a]b".into())]
        );
        let p = StatePath::parse(r#"$app.obj['x]y']"#).unwrap();
        assert_eq!(
            p.segments,
            vec![Segment::Key("obj".into()), Segment::Key("x]y".into())]
        );
        let p = StatePath::parse(r#"$app.obj["a\"b]c"]"#).unwrap();
        assert_eq!(
            p.segments,
            vec![Segment::Key("obj".into()), Segment::Key("a\"b]c".into())]
        );
        assert!(matches!(
            StatePath::parse(r#"$app.obj["a]"#),
            Err(PathError::UnclosedQuote(_))
        ));
    }

    #[test]
    fn bracket_must_be_followed_by_separator() {
        assert!(matches!(
            StatePath::parse("$app.obj[0]field"),
            Err(PathError::MissingSeparator(_))
        ));
        assert!(matches!(
            StatePath::parse(r#"$app.obj["a"]field"#),
            Err(PathError::MissingSeparator(_))
        ));
        assert!(StatePath::parse("$app.obj[0].field").is_ok());
        assert!(StatePath::parse("$app.obj[0][1]").is_ok());
    }

    #[test]
    fn missing_dollar() {
        assert!(matches!(
            StatePath::parse("app.x"),
            Err(PathError::MissingDollar(_))
        ));
    }

    #[test]
    fn unknown_scope() {
        assert!(matches!(
            StatePath::parse("$whatever.x"),
            Err(PathError::UnknownScope(_))
        ));
    }
}
