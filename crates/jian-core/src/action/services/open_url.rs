//! Strict external URL validation for the `open_url` action.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenUrlError {
    Empty,
    ControlCharacter,
    MissingScheme,
    UnsupportedScheme,
    CredentialsNotAllowed,
    MissingHost,
    MalformedHost,
    InvalidPort,
    InvalidPercentEncoding,
    BackslashNotAllowed,
}

impl OpenUrlError {
    pub fn code(&self) -> &'static str {
        match self {
            OpenUrlError::Empty => "empty_url",
            OpenUrlError::ControlCharacter => "control_character",
            OpenUrlError::MissingScheme => "missing_scheme",
            OpenUrlError::UnsupportedScheme => "unsupported_scheme",
            OpenUrlError::CredentialsNotAllowed => "credentials_not_allowed",
            OpenUrlError::MissingHost => "missing_host",
            OpenUrlError::MalformedHost => "malformed_host",
            OpenUrlError::InvalidPort => "invalid_port",
            OpenUrlError::InvalidPercentEncoding => "invalid_percent_encoding",
            OpenUrlError::BackslashNotAllowed => "backslash_not_allowed",
        }
    }
}

impl fmt::Display for OpenUrlError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for OpenUrlError {}

/// Validate an external link: only HTTP(S) URLs with a host are accepted.
/// Credentials, local files, non-HTTP schemes, control characters, malformed
/// ports/percent escapes, and backslashes are rejected.
pub fn validate_open_url(raw: &str) -> Result<(), OpenUrlError> {
    if raw.is_empty() {
        return Err(OpenUrlError::Empty);
    }
    if raw
        .chars()
        .any(|ch| ch.is_control() || ch <= ' ' || ch == '\u{7f}')
    {
        return Err(OpenUrlError::ControlCharacter);
    }
    if raw.contains('\\') {
        return Err(OpenUrlError::BackslashNotAllowed);
    }
    validate_percent_encoding(raw)?;
    let Some(scheme_end) = raw.find("://") else {
        return Err(OpenUrlError::MissingScheme);
    };
    let scheme = &raw[..scheme_end];
    if scheme.is_empty()
        || !scheme.starts_with(|ch: char| ch.is_ascii_alphabetic())
        || !scheme
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
    {
        return Err(OpenUrlError::MissingScheme);
    }
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err(OpenUrlError::UnsupportedScheme);
    }
    let rest = &raw[scheme_end + 3..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return Err(OpenUrlError::MissingHost);
    }
    if authority.contains('@') {
        return Err(OpenUrlError::CredentialsNotAllowed);
    }
    validate_authority(authority)
}

fn validate_authority(authority: &str) -> Result<(), OpenUrlError> {
    if authority.starts_with('[') {
        let Some(end) = authority.find(']') else {
            return Err(OpenUrlError::MalformedHost);
        };
        let host = &authority[1..end];
        if host.is_empty()
            || !host
                .chars()
                .all(|ch| ch.is_ascii_hexdigit() || ch == ':' || ch == '.')
        {
            return Err(OpenUrlError::MalformedHost);
        }
        let tail = &authority[end + 1..];
        if tail.is_empty() {
            return Ok(());
        }
        let Some(port) = tail.strip_prefix(':') else {
            return Err(OpenUrlError::MalformedHost);
        };
        return validate_port(port);
    }
    let mut parts = authority.split(':');
    let host = parts.next().unwrap_or_default();
    let port = parts.next();
    if parts.next().is_some() {
        return Err(OpenUrlError::MalformedHost);
    }
    if host.is_empty() {
        return Err(OpenUrlError::MissingHost);
    }
    if host.chars().any(|ch| {
        matches!(
            ch,
            '<' | '>' | '"' | '{' | '}' | '|' | '^' | '`' | '[' | ']'
        )
    }) || host.chars().all(|ch| ch == '.')
    {
        return Err(OpenUrlError::MalformedHost);
    }
    if let Some(port) = port {
        validate_port(port)?;
    }
    Ok(())
}

fn validate_port(port: &str) -> Result<(), OpenUrlError> {
    if port.is_empty() || !port.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(OpenUrlError::InvalidPort);
    }
    port.parse::<u16>()
        .map(|_| ())
        .map_err(|_| OpenUrlError::InvalidPort)
}

fn validate_percent_encoding(raw: &str) -> Result<(), OpenUrlError> {
    let bytes = raw.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len()
                || !bytes[index + 1].is_ascii_hexdigit()
                || !bytes[index + 2].is_ascii_hexdigit()
            {
                return Err(OpenUrlError::InvalidPercentEncoding);
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    Ok(())
}
