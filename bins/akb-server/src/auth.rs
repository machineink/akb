// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Bearer-token authentication with per-repository scopes.
//!
//! **Tokens** come from `--token` / `AKB_SERVER_TOKENS` and `--tokens-file`:
//! - a plain `<secret>` has full access (push and pull everywhere);
//! - `<name>:<secret>:<scope>[,<scope>]` with scopes `pull:<pattern>` or `push:<pattern>`;
//! - a token list (YAML or JSON) in `--tokens-file`, or inline in `--tokens-json` /
//!   `AKB_SERVER_TOKENS_JSON`: `[{token, name?, push: [patterns], pull: [patterns]}]`.
//!
//! Token values are never logged: [`Authenticator`]'s `Debug` shows names and scopes only.
//!
//! A pattern is a repository name, a prefix `kb/*` (every repository under `kb/`), or `*`.
//! Push implies pull.
//!
//! **Requests** carry `Authorization: Bearer <token>` (a configured secret or a token issued
//! by `GET /akb/v1/token`), or Basic credentials whose password is a configured secret. Writes
//! need push access to the repository; with `--private`, reads need pull access and the
//! federation API needs pull access to every repository holding a federated bundle.
//!
//! **Token endpoint** (Docker token flow, as oras and docker use it): `GET /akb/v1/token?
//! service=akb-server&scope=repository:<name>:pull,push` with Basic credentials (password = a
//! configured secret) returns `{token, access_token, expires_in, issued_at, scope}`. `POST
//! /akb/v1/token` takes the OAuth2 form (`grant_type=password&username=…&password=…&scope=…`). The issued token
//! grants the intersection of the requested and the allowed actions (possibly none). It is an
//! HMAC-SHA256-signed claim set whose key derives from the configured secrets, so every
//! instance with the same tokens accepts it and changing the tokens revokes it.
//!
//! **Refusals:** no or unknown credentials get `401 UNAUTHORIZED` with
//! `WWW-Authenticate: Bearer realm="<base>/akb/v1/token",service="akb-server",scope="…"`.
//! An issued token without the needed scope gets `401` with `error="insufficient_scope"` (the
//! client exchanges again for the new scope); a configured secret without it gets
//! `403 DENIED` with `error="insufficient_scope"` (no exchange can widen it).

use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest as _, Sha256};

use crate::errors::{Code, RegistryError};
use crate::state::AppState;

/// Lifetime of issued tokens, in seconds.
pub const TOKEN_TTL_SECS: u64 = 3600;

const ISSUED_PREFIX: &str = "akb1.";

/// An action on a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Read.
    Pull,
    /// Write (implies pull).
    Push,
}

impl Action {
    fn as_str(self) -> &'static str {
        match self {
            Action::Pull => "pull",
            Action::Push => "push",
        }
    }
}

/// `true` when `pattern` (`*`, `prefix/*` or a repository) covers `repo`.
pub fn pattern_matches(pattern: &str, repo: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    match pattern.strip_suffix("/*") {
        Some(prefix) => repo
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/') && rest.len() > 1),
        None => pattern == repo,
    }
}

fn valid_pattern(p: &str) -> bool {
    p == "*" || akb_oci::reference::is_valid_repository(p.strip_suffix("/*").unwrap_or(p))
}

/// What a credential may do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Access {
    /// Who (token name, or `token-<n>`).
    pub name: String,
    /// Patterns with pull access.
    #[serde(default)]
    pub pull: Vec<String>,
    /// Patterns with push (and pull) access.
    #[serde(default)]
    pub push: Vec<String>,
    /// Patterns listed by `/v2/_catalog` beyond the pullable ones (issued tokens granted
    /// `registry:catalog:*`).
    #[serde(default)]
    pub catalog: Vec<String>,
}

impl Access {
    /// Full access.
    pub fn full(name: impl Into<String>) -> Self {
        Access {
            name: name.into(),
            pull: vec!["*".into()],
            push: vec!["*".into()],
            catalog: vec![],
        }
    }

    /// `true` when `/v2/_catalog` lists `repo` to this access (under `--private`).
    pub fn lists(&self, repo: &str) -> bool {
        self.allows(Action::Pull, repo) || self.catalog.iter().any(|p| pattern_matches(p, repo))
    }

    /// `true` when this access may pull every repository.
    pub fn pulls_everything(&self) -> bool {
        self.pull.iter().chain(&self.push).any(|p| p == "*")
    }

    /// `true` when this access allows `action` on `repo`.
    pub fn allows(&self, action: Action, repo: &str) -> bool {
        let push = self.push.iter().any(|p| pattern_matches(p, repo));
        match action {
            Action::Push => push,
            Action::Pull => push || self.pull.iter().any(|p| pattern_matches(p, repo)),
        }
    }

    /// `true` for `*` push access.
    pub fn is_full(&self) -> bool {
        self.push.iter().any(|p| p == "*")
    }
}

/// A configured secret.
#[derive(Clone)]
struct Secret {
    secret: String,
    access: Access,
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Secret")
            .field("secret", &"<redacted>")
            .field("access", &self.access)
            .finish()
    }
}

/// One entry of `--tokens-file`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileEntry {
    token: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    pull: Vec<String>,
    #[serde(default)]
    push: Vec<String>,
}

/// Who presented what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Principal {
    /// A configured secret (Bearer, or the password of Basic credentials).
    Secret(Access),
    /// A token issued by the token endpoint.
    Issued(Access),
}

impl Principal {
    /// The access.
    pub fn access(&self) -> &Access {
        match self {
            Principal::Secret(a) | Principal::Issued(a) => a,
        }
    }
}

/// Claims of an issued token.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Claims {
    sub: String,
    exp: u64,
    #[serde(default)]
    pull: Vec<String>,
    #[serde(default)]
    push: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    catalog: Vec<String>,
}

/// The configured tokens and the key that signs issued tokens.
#[derive(Clone, Default)]
pub struct Authenticator {
    secrets: Vec<Secret>,
    key: [u8; 32],
}

impl std::fmt::Debug for Authenticator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Authenticator")
            .field("secrets", &self.secrets)
            .field("key", &"<redacted>")
            .finish()
    }
}

/// Where a token list came from, for error messages (never the list itself).
enum ListSource<'a> {
    File(&'a std::path::Path),
    Inline,
}

impl std::fmt::Display for ListSource<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ListSource::File(p) => write!(f, "{}", p.display()),
            ListSource::Inline => f.write_str("--tokens-json (AKB_SERVER_TOKENS_JSON)"),
        }
    }
}

/// Parse a token list (YAML or JSON) into secrets.
fn parse_token_list(text: &str, source: ListSource<'_>) -> anyhow::Result<Vec<Secret>> {
    // Parse errors quote positions, never the text (it holds secrets).
    let v = akb_okf::yaml::parse_value(text).map_err(|e| {
        anyhow::anyhow!(
            "{source}: not YAML or JSON (line {}, column {})",
            e.line,
            e.column
        )
    })?;
    let entries: Vec<FileEntry> = serde_json::from_value(v).map_err(|e| {
        anyhow::anyhow!(
            "{source}: expected a list of {{token, name?, push: [..], pull: [..]}}: {}",
            serde_error_shape(&e)
        )
    })?;
    let mut out = vec![];
    for (i, e) in entries.into_iter().enumerate() {
        if e.token.is_empty() {
            anyhow::bail!("{source}: entry {} has an empty token", i + 1);
        }
        for p in e.pull.iter().chain(&e.push) {
            if !valid_pattern(p) {
                anyhow::bail!("{source}: {p:?} is not a repository, <prefix>/* or *");
            }
        }
        out.push(Secret {
            secret: e.token,
            access: Access {
                name: e.name.unwrap_or_else(|| format!("listed-token-{}", i + 1)),
                pull: e.pull,
                push: e.push,
                catalog: vec![],
            },
        });
    }
    Ok(out)
}

/// A serde error without values from the input (serde may quote them).
fn serde_error_shape(e: &serde_json::Error) -> String {
    let msg = e.to_string();
    if msg.contains("unknown field") {
        "unknown field (allowed: token, name, push, pull)".into()
    } else if msg.contains("missing field") {
        "an entry has no `token`".into()
    } else {
        "wrong shape".into()
    }
}

fn hmac_sha256(key: &[u8; 32], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    k[..32].copy_from_slice(key);
    let (mut ipad, mut opad) = ([0x36u8; 64], [0x5cu8; 64]);
    for i in 0..64 {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let inner = Sha256::new()
        .chain_update(ipad)
        .chain_update(msg)
        .finalize();
    let outer = Sha256::new()
        .chain_update(opad)
        .chain_update(inner)
        .finalize();
    outer.into()
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
}

/// `true` when `a == b`, in time that depends only on the lengths.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// `true` for a `pull:<pattern>` / `push:<pattern>` scope item.
fn is_scope_item(s: &str) -> bool {
    s.starts_with("pull:") || s.starts_with("push:")
}

impl Authenticator {
    /// Build from `--token` values (already split at commas), the tokens file and the inline
    /// token list.
    pub fn new(
        tokens: &[String],
        tokens_file: Option<&std::path::Path>,
        tokens_json: Option<&str>,
    ) -> anyhow::Result<Self> {
        let mut secrets: Vec<Secret> = vec![];
        let add_scope = |access: &mut Access, item: &str| -> anyhow::Result<()> {
            let (action, pattern) = item.split_once(':').ok_or_else(|| {
                anyhow::anyhow!("token scope {item:?}: expected pull:<pattern> or push:<pattern>")
            })?;
            if !valid_pattern(pattern) {
                anyhow::bail!(
                    "token scope {item:?}: {pattern:?} is not a repository, <prefix>/* or *"
                );
            }
            match action {
                "pull" => access.pull.push(pattern.to_string()),
                "push" => access.push.push(pattern.to_string()),
                _ => anyhow::bail!("token scope {item:?}: unknown action {action:?}"),
            }
            Ok(())
        };
        let mut scoped_open = false;
        for raw in tokens.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
            if scoped_open && is_scope_item(raw) {
                if let Some(last) = secrets.last_mut() {
                    add_scope(&mut last.access, raw)?;
                }
                continue;
            }
            let mut parts = raw.splitn(3, ':');
            let (name, secret, scope) = (parts.next(), parts.next(), parts.next());
            match (name, secret, scope) {
                (Some(name), Some(secret), Some(scope))
                    if !name.is_empty() && !secret.is_empty() && is_scope_item(scope) =>
                {
                    let mut access = Access {
                        name: name.to_string(),
                        ..Default::default()
                    };
                    add_scope(&mut access, scope)?;
                    secrets.push(Secret {
                        secret: secret.to_string(),
                        access,
                    });
                    scoped_open = true;
                }
                _ if is_scope_item(raw) => {
                    // A stray scope (`plain,pull:*`, or a reordered list) must not become a
                    // guessable full-access secret.
                    anyhow::bail!(
                        "token scope {raw:?} follows no <name>:<secret>:<scope> token; put it after the scoped token it belongs to"
                    );
                }
                _ => {
                    secrets.push(Secret {
                        secret: raw.to_string(),
                        access: Access::full(format!("token-{}", secrets.len() + 1)),
                    });
                    scoped_open = false;
                }
            }
        }
        if let Some(path) = tokens_file {
            let text = std::fs::read_to_string(path)
                .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
            secrets.extend(parse_token_list(&text, ListSource::File(path))?);
        }
        if let Some(text) = tokens_json.filter(|t| !t.trim().is_empty()) {
            secrets.extend(parse_token_list(text, ListSource::Inline)?);
        }
        let mut h = Sha256::new().chain_update(b"akb-server issued-token key v1\0");
        let mut sorted: Vec<&str> = secrets.iter().map(|s| s.secret.as_str()).collect();
        sorted.sort();
        for s in sorted {
            h.update(s.as_bytes());
            h.update([0u8]);
        }
        Ok(Authenticator {
            secrets,
            key: h.finalize().into(),
        })
    }

    /// `true` when any token is configured (writes need one).
    pub fn enabled(&self) -> bool {
        !self.secrets.is_empty()
    }

    fn secret(&self, presented: &str) -> Option<&Access> {
        // Every configured secret is compared, each in constant time over its SHA-256, so
        // neither the position nor the length of a match leaks through timing.
        let presented = Sha256::digest(presented.as_bytes());
        let mut found = None;
        for s in &self.secrets {
            if constant_time_eq(&Sha256::digest(s.secret.as_bytes()), &presented) && found.is_none()
            {
                found = Some(&s.access);
            }
        }
        found
    }

    /// `true` when the configured credential behind `p` allows `action` on `repo`, whatever
    /// the request's own scope: a secret's access, or for an issued token the access of the
    /// configured secrets named like its subject (every one of them must allow it). Used for
    /// namespace ownership, which concerns repositories other than the one pushed to.
    pub fn credential_allows(&self, p: &Principal, action: Action, repo: &str) -> bool {
        match p {
            Principal::Secret(a) => a.allows(action, repo),
            Principal::Issued(a) => {
                let mut named = self.secrets.iter().filter(|s| s.access.name == a.name);
                let mut any = false;
                named.all(|s| {
                    any = true;
                    s.access.allows(action, repo)
                }) && any
            }
        }
    }

    /// Issue a token for `access`.
    pub fn issue(&self, access: &Access) -> String {
        let claims = Claims {
            sub: access.name.clone(),
            exp: now_secs() + TOKEN_TTL_SECS,
            pull: access.pull.clone(),
            push: access.push.clone(),
            catalog: access.catalog.clone(),
        };
        let body = b64().encode(serde_json::to_vec(&claims).unwrap_or_default());
        let sig = b64().encode(hmac_sha256(&self.key, body.as_bytes()));
        format!("{ISSUED_PREFIX}{body}.{sig}")
    }

    fn verify_issued(&self, token: &str) -> Option<Access> {
        let (body, sig) = token.strip_prefix(ISSUED_PREFIX)?.split_once('.')?;
        let want = hmac_sha256(&self.key, body.as_bytes());
        let got = b64().decode(sig).ok()?;
        if !constant_time_eq(&got, &want) {
            return None;
        }
        let claims: Claims = serde_json::from_slice(&b64().decode(body).ok()?).ok()?;
        (claims.exp > now_secs()).then_some(Access {
            name: claims.sub,
            pull: claims.pull,
            push: claims.push,
            catalog: claims.catalog,
        })
    }

    /// The principal behind the request's `Authorization` header.
    pub fn principal(&self, headers: &HeaderMap) -> Option<Principal> {
        let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
        let (scheme, rest) = v.split_once(' ')?;
        match scheme.to_ascii_lowercase().as_str() {
            "bearer" => {
                let t = rest.trim();
                if let Some(a) = self.secret(t) {
                    return Some(Principal::Secret(a.clone()));
                }
                self.verify_issued(t).map(Principal::Issued)
            }
            "basic" => {
                let raw = base64::engine::general_purpose::STANDARD
                    .decode(rest.trim())
                    .ok()?;
                let s = String::from_utf8(raw).ok()?;
                let (_, p) = s.split_once(':')?;
                self.secret(p).map(|a| Principal::Secret(a.clone()))
            }
            _ => None,
        }
    }
}

/// A requested Docker scope: `repository:<name>:<actions>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestedScope {
    /// Repository.
    pub name: String,
    /// Requested actions.
    pub actions: BTreeSet<String>,
}

/// Requested Docker scopes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Requested {
    /// `repository:<name>:<actions>` scopes.
    pub repositories: Vec<RequestedScope>,
    /// `registry:catalog:*` was requested.
    pub catalog: bool,
}

/// Parse `scope` values (each may hold several space-separated scopes): `repository` scopes
/// and `registry:catalog:*`; others are ignored.
pub fn parse_scopes<'a>(values: impl IntoIterator<Item = &'a str>) -> Requested {
    let mut out = Requested::default();
    for v in values {
        for s in v.split_whitespace() {
            if s == "registry:catalog:*" {
                out.catalog = true;
                continue;
            }
            let mut parts = s.splitn(2, ':');
            if parts.next() != Some("repository") {
                continue;
            }
            let Some(rest) = parts.next() else { continue };
            // The name may not contain ':', but actions follow the last one.
            let Some((name, actions)) = rest.rsplit_once(':') else {
                continue;
            };
            out.repositories.push(RequestedScope {
                name: name.to_string(),
                actions: actions
                    .split(',')
                    .filter(|a| !a.is_empty())
                    .map(str::to_string)
                    .collect(),
            });
        }
    }
    out
}

/// The access an issued token gets: the requested actions that `allowed` permits; a catalog
/// request lists the repositories `allowed` may pull.
pub fn intersect(allowed: &Access, requested: &Requested) -> Access {
    let mut out = Access {
        name: allowed.name.clone(),
        ..Default::default()
    };
    if requested.catalog {
        out.catalog = allowed.pull.iter().chain(&allowed.push).cloned().collect();
        out.catalog.sort();
        out.catalog.dedup();
    }
    for r in &requested.repositories {
        let wants = |a: &str| r.actions.contains(a) || r.actions.contains("*");
        if wants("push") && allowed.allows(Action::Push, &r.name) {
            out.push.push(r.name.clone());
        } else if wants("pull") && allowed.allows(Action::Pull, &r.name) {
            out.pull.push(r.name.clone());
        }
    }
    out.pull.sort();
    out.pull.dedup();
    out.push.sort();
    out.push.dedup();
    out
}

/// The first value of a (possibly comma-separated, proxy-chained) header.
fn first_header_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)?
        .to_str()
        .ok()?
        .split(',')
        .next()
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

/// `true` for a `host[:port]` that can go into a URL as is (DNS name, IPv4 or bracketed IPv6).
pub fn is_plain_host(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 255
        && h.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'))
}

/// `true` when the base URL comes from the request's forwarded headers (`--trust-forwarded-headers`
/// without `--public-url`): `Location` headers are then absolute.
pub fn uses_forwarded_base(state: &AppState) -> bool {
    state.config.public_url.is_none() && state.config.trust_forwarded_headers
}

/// The public base URL: `--public-url`; else, with `--trust-forwarded-headers`,
/// `<X-Forwarded-Proto>://<X-Forwarded-Host>` (each falling back to `http` and `Host`); else
/// `http://<Host>`. A `Host` or `X-Forwarded-Host` that is not a plain `host[:port]` is
/// ignored (the listen address stands in), so request headers cannot inject text into
/// challenges, `Location`s or federation refs.
pub fn base_url(state: &AppState, headers: &HeaderMap) -> String {
    if let Some(u) = &state.config.public_url {
        return u.trim_end_matches('/').to_string();
    }
    let host_header = || {
        headers
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .filter(|h| is_plain_host(h))
            .map(str::to_string)
            .unwrap_or_else(|| state.config.listen.to_string())
    };
    if state.config.trust_forwarded_headers {
        let scheme = first_header_value(headers, "x-forwarded-proto")
            .map(str::to_ascii_lowercase)
            .filter(|p| p == "http" || p == "https")
            .unwrap_or_else(|| "http".to_string());
        let host = first_header_value(headers, "x-forwarded-host")
            .filter(|h| is_plain_host(h))
            .map(str::to_string)
            .unwrap_or_else(host_header);
        return format!("{scheme}://{host}");
    }
    format!("http://{}", host_header())
}

fn challenge_value(
    state: &AppState,
    headers: &HeaderMap,
    scope: Option<&str>,
    error: Option<&str>,
) -> String {
    let mut c = format!(
        "Bearer realm=\"{}/akb/v1/token\",service=\"akb-server\"",
        base_url(state, headers)
    );
    if let Some(s) = scope.filter(|s| !s.is_empty()) {
        c.push_str(&format!(",scope=\"{s}\""));
    }
    if let Some(e) = error {
        c.push_str(&format!(",error=\"{e}\""));
    }
    c
}

/// The `401` registry error with a Bearer challenge.
pub fn challenge(state: &AppState, headers: &HeaderMap, scope: Option<&str>) -> RegistryError {
    RegistryError::new(
        StatusCode::UNAUTHORIZED,
        Code::Unauthorized,
        "authentication required",
    )
    .header(
        header::WWW_AUTHENTICATE,
        &challenge_value(state, headers, scope, None),
    )
}

/// The refusal for a valid credential without the needed scope: `401` (issued tokens: the
/// client may exchange again) or `403 DENIED` (configured secrets), both with
/// `error="insufficient_scope"`.
pub fn insufficient(
    state: &AppState,
    headers: &HeaderMap,
    principal: &Principal,
    scope: &str,
) -> RegistryError {
    let (status, code) = match principal {
        Principal::Issued(_) => (StatusCode::UNAUTHORIZED, Code::Unauthorized),
        Principal::Secret(_) => (StatusCode::FORBIDDEN, Code::Denied),
    };
    RegistryError::new(
        status,
        code,
        format!(
            "token {:?} lacks the scope {scope}",
            principal.access().name
        ),
    )
    .detail(json!({"required": scope}))
    .header(
        header::WWW_AUTHENTICATE,
        &challenge_value(state, headers, Some(scope), Some("insufficient_scope")),
    )
}

/// The Docker scope string for an action on a repository.
pub fn scope_for(action: Action, repo: &str) -> String {
    match action {
        Action::Pull => format!("repository:{repo}:pull"),
        Action::Push => format!("repository:{repo}:pull,push"),
    }
}

/// Require `action` on `repo`: `Ok` with the principal (if any), or the refusal.
pub fn require(
    state: &AppState,
    headers: &HeaderMap,
    action: Action,
    repo: &str,
) -> Result<Option<Principal>, RegistryError> {
    let p = state.auth.principal(headers);
    let scope = scope_for(action, repo);
    match &p {
        None => Err(challenge(state, headers, Some(&scope))),
        Some(pr) if !pr.access().allows(action, repo) => {
            Err(insufficient(state, headers, pr, &scope))
        }
        Some(_) => Ok(p),
    }
}

/// The scopes of `requested` in challenge form (`repository:<name>:<actions>` …).
fn scope_list(requested: &Requested) -> String {
    let mut scopes: Vec<String> = requested
        .repositories
        .iter()
        .map(|r| {
            format!(
                "repository:{}:{}",
                r.name,
                r.actions.iter().cloned().collect::<Vec<_>>().join(",")
            )
        })
        .collect();
    if requested.catalog {
        scopes.push("registry:catalog:*".into());
    }
    scopes.join(" ")
}

/// Issue a token for the requested scopes `access` allows: `{token, access_token, expires_in,
/// issued_at, scope, access}`.
fn grant(state: &AppState, access: &Access, requested: &Requested) -> Response {
    let granted = intersect(access, requested);
    let token = state.auth.issue(&granted);
    let issued_at = akb_okf::Instant::now().to_rfc3339();
    let mut access_list = vec![];
    let mut scopes = vec![];
    for (names, actions) in [
        (&granted.push, vec![Action::Pull, Action::Push]),
        (&granted.pull, vec![Action::Pull]),
    ] {
        for n in names {
            let actions: Vec<&str> = actions.iter().map(|a| a.as_str()).collect();
            scopes.push(format!("repository:{n}:{}", actions.join(",")));
            access_list.push(json!({
                "type": "repository",
                "name": n,
                "actions": actions,
            }));
        }
    }
    if requested.catalog {
        scopes.push("registry:catalog:*".into());
    }
    (
        StatusCode::OK,
        axum::Json(json!({
            "token": token,
            "access_token": token,
            "expires_in": TOKEN_TTL_SECS,
            "issued_at": issued_at,
            "scope": scopes.join(" "),
            "access": access_list,
        })),
    )
        .into_response()
}

/// `GET /akb/v1/token`: exchange Basic credentials (password = a configured secret) or a
/// Bearer secret for a token limited to the requested scopes the secret allows.
pub fn token_endpoint(
    state: &AppState,
    headers: &HeaderMap,
    query: &[(String, String)],
) -> Response {
    let requested = parse_scopes(
        query
            .iter()
            .filter(|(k, _)| k == "scope")
            .map(|(_, v)| v.as_str()),
    );
    let Some(Principal::Secret(access)) = state.auth.principal(headers) else {
        return challenge(state, headers, Some(&scope_list(&requested))).into_response();
    };
    grant(state, &access, &requested)
}

/// `POST /akb/v1/token`: the OAuth2 form flow (`grant_type=password`, `username`,
/// `password` = a configured secret, space-separated `scope`). Without `grant_type`, the
/// request's Basic or Bearer credentials are used as with `GET`; `refresh_token` and other
/// grants get `400 unsupported_grant_type` (this server issues no refresh tokens).
pub fn token_form_endpoint(
    state: &AppState,
    headers: &HeaderMap,
    form: &[(String, String)],
) -> Response {
    let field = |k: &str| form.iter().find(|(f, _)| f == k).map(|(_, v)| v.as_str());
    let requested = parse_scopes(
        form.iter()
            .filter(|(k, _)| k == "scope")
            .map(|(_, v)| v.as_str()),
    );
    let access = match field("grant_type") {
        Some("password") => field("password")
            .and_then(|p| state.auth.secret(p))
            .cloned(),
        None => match state.auth.principal(headers) {
            Some(Principal::Secret(a)) => Some(a),
            _ => None,
        },
        Some(other) => {
            return (
                StatusCode::BAD_REQUEST,
                axum::Json(json!({
                    "error": "unsupported_grant_type",
                    "error_description": format!("grant_type {other:?} is not supported; use password (this server issues no refresh tokens)"),
                })),
            )
                .into_response();
        }
    };
    match access {
        Some(a) => grant(state, &a, &requested),
        None => challenge(state, headers, Some(&scope_list(&requested))).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwarded_header_values() {
        let mut h = HeaderMap::new();
        h.insert("x-forwarded-proto", "https, http".parse().unwrap());
        h.insert("x-forwarded-host", "kb.example.com".parse().unwrap());
        assert_eq!(first_header_value(&h, "x-forwarded-proto"), Some("https"));
        assert_eq!(
            first_header_value(&h, "x-forwarded-host"),
            Some("kb.example.com")
        );
        assert_eq!(first_header_value(&h, "x-missing"), None);
        assert!(is_plain_host("kb.example.com:8443") && is_plain_host("[::1]:5000"));
        assert!(!is_plain_host("evil.com/path") && !is_plain_host("a\"b") && !is_plain_host(""));
    }

    #[test]
    fn patterns() {
        assert!(pattern_matches("*", "kb/a"));
        assert!(pattern_matches("kb/*", "kb/a"));
        assert!(pattern_matches("kb/*", "kb/a/b"));
        assert!(!pattern_matches("kb/*", "kb"));
        assert!(!pattern_matches("kb/*", "kbx/a"));
        assert!(pattern_matches("kb/a", "kb/a"));
        assert!(!pattern_matches("kb/a", "kb/ab"));
        assert!(valid_pattern("kb/*") && valid_pattern("*") && valid_pattern("kb/a"));
        assert!(!valid_pattern("KB/*") && !valid_pattern("kb/**"));
    }

    #[test]
    fn token_specs_parse() {
        let tokens: Vec<String> = ["plain", "ci:s3cret:push:kb/*", "pull:*", "ro:r:pull:kb/a"]
            .map(String::from)
            .to_vec();
        let a = Authenticator::new(&tokens, None, None).unwrap();
        assert_eq!(a.secrets.len(), 3);
        assert!(a.secrets[0].access.is_full());
        let ci = &a.secrets[1].access;
        assert_eq!(ci.name, "ci");
        assert!(ci.allows(Action::Push, "kb/x") && !ci.allows(Action::Push, "other/x"));
        assert!(ci.allows(Action::Pull, "other/x"));
        let ro = &a.secrets[2].access;
        assert!(ro.allows(Action::Pull, "kb/a") && !ro.allows(Action::Push, "kb/a"));
        assert!(!ro.allows(Action::Pull, "kb/b"));
        assert!(Authenticator::new(&["x:y:push:BAD".into()], None, None).is_err());
        // A plain secret with colons stays a full-access secret.
        let a = Authenticator::new(&["user:pass".into()], None, None).unwrap();
        assert!(a.secrets[0].access.is_full());
        assert_eq!(a.secrets[0].secret, "user:pass");
    }

    #[test]
    fn stray_scope_items_are_refused_not_full_access_secrets() {
        // F1: a scope after a plain secret, or first in the list, used to become a guessable
        // full-access secret (`Authorization: Bearer pull:*`).
        for tokens in [
            vec!["plainsecret", "pull:*"],
            vec!["pull:*"],
            vec!["ro:x:pull:kb/a", "admin", "pull:*"],
            vec!["push:kb/*", "ci:s:push:kb/*"],
        ] {
            let tokens: Vec<String> = tokens.into_iter().map(String::from).collect();
            let e = Authenticator::new(&tokens, None, None)
                .unwrap_err()
                .to_string();
            assert!(e.contains("follows no"), "{tokens:?}: {e}");
        }
        // A scope right after a scoped token still extends it.
        let tokens: Vec<String> = ["admin", "ro:x:pull:kb/a", "pull:other/*"]
            .map(String::from)
            .to_vec();
        let a = Authenticator::new(&tokens, None, None).unwrap();
        assert_eq!(a.secrets.len(), 2);
        assert!(a.secrets[1].access.allows(Action::Pull, "other/b"));
        let mut h = HeaderMap::new();
        h.insert(header::AUTHORIZATION, "Bearer pull:*".parse().unwrap());
        assert_eq!(a.principal(&h), None);
    }

    #[test]
    fn secrets_compare_in_constant_time() {
        // I7: configured secrets go through `constant_time_eq`, like issued tokens.
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd") && !constant_time_eq(b"abc", b"ab"));
        let a = Authenticator::new(&["first".into(), "second".into()], None, None).unwrap();
        assert_eq!(a.secret("second").unwrap().name, "token-2");
        assert_eq!(a.secret("first").unwrap().name, "token-1");
        assert!(a.secret("secon").is_none() && a.secret("").is_none());
    }

    #[test]
    fn tokens_file_parses_yaml_and_json() {
        let t = tempfile::tempdir().unwrap();
        let y = t.path().join("tokens.yaml");
        std::fs::write(
            &y,
            "- token: abc\n  name: ci\n  push: [\"kb/*\"]\n- token: def\n  pull: [\"*\"]\n",
        )
        .unwrap();
        let a = Authenticator::new(&[], Some(&y), None).unwrap();
        assert_eq!(a.secrets.len(), 2);
        assert!(a.secrets[0].access.allows(Action::Push, "kb/a"));
        assert!(!a.secrets[1].access.allows(Action::Push, "kb/a"));
        let j = t.path().join("tokens.json");
        std::fs::write(&j, r#"[{"token": "x", "push": ["*"]}]"#).unwrap();
        assert!(
            Authenticator::new(&[], Some(&j), None).unwrap().secrets[0]
                .access
                .is_full()
        );
        std::fs::write(&j, r#"[{"token": "x", "admin": true}]"#).unwrap();
        assert!(Authenticator::new(&[], Some(&j), None).is_err());
    }

    #[test]
    fn inline_token_lists_merge_and_never_echo_secrets() {
        let a = Authenticator::new(
            &["plain-secret".into()],
            None,
            Some(r#"[{"token": "inline-secret", "name": "deploy", "push": ["kb/*"]}]"#),
        )
        .unwrap();
        assert_eq!(a.secrets.len(), 2);
        assert_eq!(a.secrets[1].access.name, "deploy");
        assert!(a.secrets[1].access.allows(Action::Push, "kb/a"));
        // YAML works inline too.
        let y = Authenticator::new(&[], None, Some("- token: y-secret\n  pull: ['*']\n")).unwrap();
        assert!(y.secrets[0].access.allows(Action::Pull, "x"));
        // Debug output and errors never contain token values.
        let dbg = format!("{a:?}");
        assert!(
            !dbg.contains("plain-secret") && !dbg.contains("inline-secret"),
            "{dbg}"
        );
        for bad in [
            r#"[{"token": "leak-me", "push": ["BAD"]}]"#,
            r#"[{"token": "leak-me", "admin": true}]"#,
            r#"{"token": "leak-me"}"#,
            "[{token: leak-me, push: [unclosed",
        ] {
            let e = Authenticator::new(&[], None, Some(bad))
                .unwrap_err()
                .to_string();
            assert!(!e.contains("leak-me"), "{e}");
            assert!(e.contains("AKB_SERVER_TOKENS_JSON"), "{e}");
        }
    }

    #[test]
    fn issued_tokens_verify_and_intersect() {
        let a = Authenticator::new(&["ci:s3cret:push:kb/*".into()], None, None).unwrap();
        let ci = a.secrets[0].access.clone();
        let req = parse_scopes([
            "repository:kb/a:pull,push repository:other/x:pull,push",
            "repository:kb/b:pull",
        ]);
        assert_eq!(req.repositories.len(), 3);
        assert!(!req.catalog);
        let g = intersect(&ci, &req);
        assert_eq!(g.push, vec!["kb/a"]);
        assert_eq!(g.pull, vec!["kb/b"]);
        assert!(g.catalog.is_empty());
        let cat = intersect(&ci, &parse_scopes(["registry:catalog:*"]));
        assert!(cat.push.is_empty() && cat.lists("kb/z") && !cat.lists("other/z"));
        let t = a.issue(&g);
        let back = a.verify_issued(&t).unwrap();
        assert_eq!(back, g);
        // Tampering and other keys are refused.
        let mut bad = t.clone();
        bad.push('x');
        assert!(a.verify_issued(&bad).is_none());
        let other = Authenticator::new(&["different".into()], None, None).unwrap();
        assert!(other.verify_issued(&t).is_none());
    }

    #[test]
    fn issued_tokens_carry_their_credentials_ownership() {
        let a =
            Authenticator::new(&["admin".into(), "team:t:push:team/*".into()], None, None).unwrap();
        let narrow = |name: &str| Access {
            name: name.into(),
            push: vec!["team/x".into()],
            ..Default::default()
        };
        let admin = Principal::Issued(narrow("token-1"));
        let team = Principal::Issued(narrow("team"));
        assert!(a.credential_allows(&admin, Action::Push, "kb/a"));
        assert!(!a.credential_allows(&team, Action::Push, "kb/a"));
        assert!(a.credential_allows(&team, Action::Push, "team/y"));
        assert!(!a.credential_allows(&Principal::Issued(narrow("nobody")), Action::Push, "team/x"));
        let secret = Principal::Secret(a.secrets[1].access.clone());
        assert!(!a.credential_allows(&secret, Action::Push, "kb/a"));
    }

    #[test]
    fn hmac_sha256_matches_the_reference() {
        // HMAC-SHA256 with a 32-byte key of 0x0b and "Hi There" (Python's hmac module).
        let key = [0x0bu8; 32];
        let got = hmac_sha256(&key, b"Hi There");
        let hex: String = got.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "198a607eb44bfbc69903a0f1cf2bbdc5ba0aa3f3d9ae3c1c7a3b1696a0b68cf7"
        );
    }
}
