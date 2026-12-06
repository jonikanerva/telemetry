//! The agent token: read-only access of the owner's agent (ADR 0020).
//!
//! The agent sends `Authorization: Bearer <token>` with a token of 64
//! lowercase hex digits (32 random bytes). The server holds only the
//! SHA-256 digest of the 32 bytes, from the optional variable
//! `WEB_AGENT_TOKEN_SHA256`. A plain hash is enough, because the token has
//! 256 random bits: no guess list makes a search shorter, so a slow hash
//! such as Argon2 adds no protection.
//!
//! Rules of the guard (`super::guard`):
//!
//! - A request to an API route with an `Authorization` header is judged
//!   only as an agent request. The guard reads no cookie and no session
//!   for it.
//! - The request must have exactly one `Authorization` header in the exact
//!   form `Bearer <64 lowercase hex digits>`.
//! - Without the variable, agent access is off: every agent request gets
//!   401.
//! - Only the routes of [`AGENT_ROUTES`] with the method `GET` accept the
//!   token. The list is "deny unless listed": a new route does not accept
//!   the token without a change here.
//! - A request with the header to a matched route with another method
//!   gets 405, and an unknown `/api/` path gets 404, both in the normal
//!   problem format, as for a request without a session: the router
//!   answers before the guard (`route_layer`). Every other refusal is the
//!   401 problem `unauthenticated`. The server never reads a token from
//!   the query string.
//!
//! Neither the token nor the digest reaches a log, an error, or a `Debug`
//! output. The command `new-agent-token` makes a token and its digest.

use std::ffi::OsString;
use std::fmt;
use std::io::Write;

use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, Method};
use sha2::{Digest as _, Sha256};
use subtle::ConstantTimeEq as _;

use super::token::{TOKEN_BYTES, parse_hex, to_hex};
use crate::config::ConfigError;

/// The name of the variable that holds the digest of the agent token.
pub const TOKEN_HASH_VARIABLE: &str = "WEB_AGENT_TOKEN_SHA256";

/// The routes that accept the agent token, each with the method `GET`
/// only.
pub const AGENT_ROUTES: [&str; 3] = ["/api/v1/snapshot", "/api/v1/battery", "/api/v1/consumption"];

/// The scheme and the space before the token, in this exact form.
const SCHEME: &[u8] = b"Bearer ";

/// The token of an agent request. It is a secret.
pub struct AgentToken([u8; TOKEN_BYTES]);

impl fmt::Debug for AgentToken {
    // The token is a secret. Print no byte of it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AgentToken([redacted])")
    }
}

/// The SHA-256 digest of the agent token, from `WEB_AGENT_TOKEN_SHA256`.
#[derive(Clone, PartialEq, Eq)]
pub struct TokenDigest([u8; TOKEN_BYTES]);

impl fmt::Debug for TokenDigest {
    // The digest identifies the token. Print no byte of it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokenDigest([redacted])")
    }
}

impl TokenDigest {
    /// The digest of `token`.
    #[must_use]
    pub fn of(token: &AgentToken) -> Self {
        Self(Sha256::digest(token.0).into())
    }

    /// Reads the optional variable `WEB_AGENT_TOKEN_SHA256`. Unset gives
    /// `None`: agent access is off.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Invalid`] with the variable name and a static
    /// reason when the value is set but is not 64 lowercase hex digits. The
    /// server then does not start.
    pub fn from_variable(value: Option<OsString>) -> Result<Option<Self>, ConfigError> {
        let Some(value) = value else {
            return Ok(None);
        };
        value
            .to_str()
            .and_then(|text| parse_hex(text.as_bytes()))
            .map(|bytes| Some(Self(bytes)))
            .ok_or(ConfigError::Invalid {
                name: TOKEN_HASH_VARIABLE,
                reason: "expected the SHA-256 digest as 64 lowercase hex digits",
            })
    }

    /// Compares the digest of `token` with this digest in constant time.
    #[must_use]
    pub fn matches(&self, token: &AgentToken) -> bool {
        bool::from(Self::of(token).0.ct_eq(&self.0))
    }
}

/// The `Authorization` headers of a request.
#[derive(Debug)]
pub enum Presented {
    /// No `Authorization` header: not an agent request.
    None,
    /// More than one header, or one header in another form.
    Malformed,
    /// One header with a well-formed token.
    Token(AgentToken),
}

/// Reads the `Authorization` headers of a request.
#[must_use]
pub fn presented(headers: &HeaderMap) -> Presented {
    let mut values = headers.get_all(AUTHORIZATION).iter();
    match (values.next(), values.next()) {
        (None, _) => Presented::None,
        (Some(value), None) => value
            .as_bytes()
            .strip_prefix(SCHEME)
            .and_then(parse_hex)
            .map_or(Presented::Malformed, |bytes| {
                Presented::Token(AgentToken(bytes))
            }),
        (Some(_), Some(_)) => Presented::Malformed,
    }
}

/// Checks an agent request with a well-formed token. Returns the static
/// reason of a refusal, for the log.
///
/// # Errors
///
/// Returns the reason: `agent_off`, `agent_method`, `agent_route`, or
/// `agent_token`.
pub fn check(
    digest: Option<&TokenDigest>,
    method: &Method,
    route: &str,
    token: &AgentToken,
) -> Result<(), &'static str> {
    let Some(digest) = digest else {
        return Err("agent_off");
    };
    if method != Method::GET {
        return Err("agent_method");
    }
    if !AGENT_ROUTES.contains(&route) {
        return Err("agent_route");
    }
    if !digest.matches(token) {
        return Err("agent_token");
    }
    Ok(())
}

/// A failure of `new-agent-token`. The text holds no token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NewTokenError {
    /// The system gave no random bytes.
    #[error("the system gave no random bytes")]
    Random,
    /// Standard output cannot be written.
    #[error("cannot write the token to standard output")]
    Write,
}

/// Makes a new agent token from the random source of the operating system
/// and writes two lines to `output`: the token for the agent and the
/// variable line for the server.
///
/// ```text
/// agent_token=<64 lowercase hex digits>
/// WEB_AGENT_TOKEN_SHA256=<64 lowercase hex digits>
/// ```
///
/// # Errors
///
/// Returns [`NewTokenError`]; the error holds no token.
pub fn new_agent_token(output: &mut impl Write) -> Result<(), NewTokenError> {
    let mut bytes = [0_u8; TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|_| NewTokenError::Random)?;
    let token = AgentToken(bytes);
    let lines = format!(
        "agent_token={}\n{TOKEN_HASH_VARIABLE}={}\n",
        to_hex(&token.0),
        to_hex(&TokenDigest::of(&token).0)
    );
    output
        .write_all(lines.as_bytes())
        .and_then(|()| output.flush())
        .map_err(|_| NewTokenError::Write)
}

/// The digest of a token in its hex form, for the tests of the guard.
#[cfg(test)]
pub(crate) fn digest_of_hex(token: &str) -> TokenDigest {
    let bytes = parse_hex(token.as_bytes()).unwrap_or_default();
    TokenDigest::of(&AgentToken(bytes))
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    /// The SHA-256 digest of 32 zero bytes, from an independent tool:
    /// `head -c 32 /dev/zero | shasum -a 256`.
    const ZERO_TOKEN_DIGEST: &str =
        "66687aadf862bd776c8fc18b8e9f8e20089714856ee233b3902a591d0d5f2925";

    fn headers(values: &[&[u8]]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(AUTHORIZATION, HeaderValue::from_bytes(value).unwrap());
        }
        headers
    }

    #[test]
    fn the_digest_is_sha256_of_the_32_token_bytes() {
        let digest = TokenDigest::of(&AgentToken([0; TOKEN_BYTES]));
        assert_eq!(to_hex(&digest.0), ZERO_TOKEN_DIGEST);
    }

    #[test]
    fn the_variable_is_optional_and_strict() {
        assert_eq!(TokenDigest::from_variable(None), Ok(None));
        let digest = TokenDigest::from_variable(Some(ZERO_TOKEN_DIGEST.into()))
            .unwrap()
            .unwrap();
        assert!(digest.matches(&AgentToken([0; TOKEN_BYTES])));
        assert!(!digest.matches(&AgentToken([1; TOKEN_BYTES])));
        let upper = ZERO_TOKEN_DIGEST.to_uppercase();
        let spaced = format!("{ZERO_TOKEN_DIGEST} ");
        for text in ["", &upper, &spaced, &ZERO_TOKEN_DIGEST[1..], "not hex"] {
            let error = TokenDigest::from_variable(Some(text.into())).unwrap_err();
            assert_eq!(error.name(), TOKEN_HASH_VARIABLE, "{text:?}");
        }
    }

    #[test]
    fn the_error_and_the_debug_output_hold_no_value() {
        let secret = format!("{}zz", &ZERO_TOKEN_DIGEST[..62]);
        let error = TokenDigest::from_variable(Some(secret.clone().into())).unwrap_err();
        let text = format!("{error} {error:?}");
        assert!(!text.contains(&secret[..16]), "{text}");
        assert!(text.contains(TOKEN_HASH_VARIABLE), "{text}");
        let digest = TokenDigest::from_variable(Some(ZERO_TOKEN_DIGEST.into()))
            .unwrap()
            .unwrap();
        assert_eq!(format!("{digest:?}"), "TokenDigest([redacted])");
        assert_eq!(
            format!("{:?}", AgentToken([0xab; TOKEN_BYTES])),
            "AgentToken([redacted])"
        );
        let presented = presented(&headers(
            &[format!("Bearer {}", "ab".repeat(32)).as_bytes()],
        ));
        assert!(!format!("{presented:?}").contains("abab"));
    }

    #[test]
    fn only_one_header_of_the_exact_form_is_a_token() {
        let hex = "ab".repeat(32);
        assert!(matches!(presented(&headers(&[])), Presented::None));
        assert!(matches!(
            presented(&headers(&[format!("Bearer {hex}").as_bytes()])),
            Presented::Token(_)
        ));
        let malformed = [
            format!("bearer {hex}"),
            format!("BEARER {hex}"),
            format!("Bearer  {hex}"),
            format!("Bearer {hex} "),
            format!("Bearer {}", hex.to_uppercase()),
            format!("Bearer {}", &hex[2..]),
            format!("Bearer {hex}00"),
            format!("Basic {hex}"),
            hex.clone(),
            "Bearer".to_owned(),
            String::new(),
        ];
        for value in &malformed {
            assert!(
                matches!(
                    presented(&headers(&[value.as_bytes()])),
                    Presented::Malformed
                ),
                "{value:?}"
            );
        }
        let twice = format!("Bearer {hex}");
        assert!(matches!(
            presented(&headers(&[twice.as_bytes(), twice.as_bytes()])),
            Presented::Malformed
        ));
        assert!(matches!(
            presented(&headers(&[b"Bearer \xff"])),
            Presented::Malformed
        ));
    }

    #[test]
    fn the_check_needs_the_variable_a_get_an_allowlisted_route_and_the_token() {
        let digest = TokenDigest::from_variable(Some(ZERO_TOKEN_DIGEST.into()))
            .unwrap()
            .unwrap();
        let token = AgentToken([0; TOKEN_BYTES]);
        for route in AGENT_ROUTES {
            assert_eq!(check(Some(&digest), &Method::GET, route, &token), Ok(()));
        }
        assert_eq!(
            check(None, &Method::GET, AGENT_ROUTES[0], &token),
            Err("agent_off")
        );
        for method in [Method::HEAD, Method::POST, Method::PUT, Method::DELETE] {
            assert_eq!(
                check(Some(&digest), &method, AGENT_ROUTES[0], &token),
                Err("agent_method")
            );
        }
        for route in ["/api/v1/session", "/api/v1/snapshot/", "/api/v2/snapshot"] {
            assert_eq!(
                check(Some(&digest), &Method::GET, route, &token),
                Err("agent_route")
            );
        }
        assert_eq!(
            check(
                Some(&digest),
                &Method::GET,
                AGENT_ROUTES[0],
                &AgentToken([1; TOKEN_BYTES])
            ),
            Err("agent_token")
        );
    }

    #[test]
    fn a_new_token_matches_its_digest_line() {
        let mut output = Vec::new();
        new_agent_token(&mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        let token = lines[0].strip_prefix("agent_token=").unwrap();
        let digest = lines[1].strip_prefix("WEB_AGENT_TOKEN_SHA256=").unwrap();
        let digest = TokenDigest::from_variable(Some(digest.into()))
            .unwrap()
            .unwrap();
        let header = format!("Bearer {token}");
        let Presented::Token(token) = presented(&headers(&[header.as_bytes()])) else {
            panic!("the token line is not a well-formed token");
        };
        assert!(digest.matches(&token));
        let mut again = Vec::new();
        new_agent_token(&mut again).unwrap();
        assert_ne!(again, text.as_bytes(), "each token is new");
    }
}
