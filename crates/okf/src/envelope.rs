// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Structured errors with stable exit codes and JSON envelopes, shared by the
//! CLI, the MCP server and the WASM bindings.

use serde::Serialize;
use serde_json::{Value, json};

/// Error category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Spec violation, concept not found, promoted warning.
    Validation,
    /// Filesystem or I/O failure.
    Io,
    /// Unexpected internal failure.
    Internal,
    /// Bad arguments.
    Usage,
    /// A precondition failed: the target changed since it was read (`if_match`).
    Conflict,
    /// Another writer holds the bundle lock; retry.
    Busy,
    /// A registry or server refused the credentials or the operation (HTTP 401, 403, 405).
    Auth,
}

/// Stable exit codes.
pub mod exit {
    /// Success.
    pub const OK: i32 = 0;
    /// Validation error or promoted warning.
    pub const VALIDATION: i32 = 1;
    /// Filesystem or I/O error.
    pub const IO: i32 = 2;
    /// Internal error.
    pub const INTERNAL: i32 = 3;
    /// Usage error.
    pub const USAGE: i32 = 4;
    /// Precondition failed: the target changed since it was read.
    pub const CONFLICT: i32 = 5;
    /// The bundle is locked by another writer; retryable.
    pub const BUSY: i32 = 6;
    /// A registry or server refused the credentials or the operation.
    pub const AUTH: i32 = 7;
}

/// Exit code documentation, in stable order.
pub const EXIT_CODES: [(i32, &str); 8] = [
    (exit::OK, "success"),
    (
        exit::VALIDATION,
        "validation error, concept not found, or promoted warning",
    ),
    (exit::IO, "filesystem or I/O error"),
    (exit::INTERNAL, "internal error (unexpected)"),
    (
        exit::USAGE,
        "usage error (missing args, unknown command or flag)",
    ),
    (
        exit::CONFLICT,
        "conflict: the target changed since it was read (if_match)",
    ),
    (
        exit::BUSY,
        "busy: another writer holds the bundle lock (retryable)",
    ),
    (
        exit::AUTH,
        "auth: a registry or server refused the credentials or the operation (401, 403, 405)",
    ),
];

/// A structured error.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct OkfError {
    /// Category.
    pub kind: Kind,
    /// Message.
    pub message: String,
    /// Optional fix hint.
    pub hint: Option<String>,
}

impl OkfError {
    /// Validation error.
    pub fn validation(msg: impl Into<String>) -> Self {
        Self {
            kind: Kind::Validation,
            message: msg.into(),
            hint: None,
        }
    }
    /// I/O error.
    pub fn io(msg: impl Into<String>) -> Self {
        Self {
            kind: Kind::Io,
            message: msg.into(),
            hint: None,
        }
    }
    /// Usage error.
    pub fn usage(msg: impl Into<String>) -> Self {
        Self {
            kind: Kind::Usage,
            message: msg.into(),
            hint: None,
        }
    }
    /// Internal error.
    pub fn internal(msg: impl Into<String>) -> Self {
        Self {
            kind: Kind::Internal,
            message: msg.into(),
            hint: None,
        }
    }
    /// Conflict error (precondition failed).
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self {
            kind: Kind::Conflict,
            message: msg.into(),
            hint: None,
        }
    }
    /// Auth error: credentials missing or refused, or the operation denied.
    pub fn auth(msg: impl Into<String>) -> Self {
        Self {
            kind: Kind::Auth,
            message: msg.into(),
            hint: None,
        }
    }
    /// Busy error (lock held elsewhere; retryable).
    pub fn busy(msg: impl Into<String>) -> Self {
        Self {
            kind: Kind::Busy,
            message: msg.into(),
            hint: None,
        }
    }
    /// Attach a hint.
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
    /// Process exit code.
    pub fn exit_code(&self) -> i32 {
        match self.kind {
            Kind::Validation => exit::VALIDATION,
            Kind::Io => exit::IO,
            Kind::Internal => exit::INTERNAL,
            Kind::Usage => exit::USAGE,
            Kind::Conflict => exit::CONFLICT,
            Kind::Busy => exit::BUSY,
            Kind::Auth => exit::AUTH,
        }
    }
    /// `{"error": {kind, code, reason, message, hint?}}`.
    pub fn envelope(&self) -> Value {
        let (code, reason) = match self.kind {
            Kind::Validation => (400, "validationError"),
            Kind::Io => (500, "ioError"),
            Kind::Internal => (500, "internalError"),
            Kind::Usage => (400, "usageError"),
            Kind::Conflict => (409, "conflict"),
            Kind::Busy => (503, "busy"),
            Kind::Auth => (401, "authError"),
        };
        let mut inner =
            json!({"kind": self.kind, "code": code, "reason": reason, "message": self.message});
        if let Some(h) = &self.hint {
            inner["hint"] = json!(h);
        }
        json!({"error": inner})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_errors_have_their_own_kind_and_exit_code() {
        let e = OkfError::auth("registry returned 403").with_hint("check the token scope");
        assert_eq!(e.exit_code(), exit::AUTH);
        let env = e.envelope();
        assert_eq!(env["error"]["kind"], "auth");
        assert_eq!(env["error"]["code"], 401);
        assert_eq!(env["error"]["reason"], "authError");
        assert!(EXIT_CODES.iter().any(|(c, _)| *c == exit::AUTH));
    }
}
