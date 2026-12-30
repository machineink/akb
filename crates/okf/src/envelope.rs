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
}

/// Exit code documentation, in stable order.
pub const EXIT_CODES: [(i32, &str); 5] = [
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
        }
    }
    /// `{"error": {kind, code, reason, message, hint?}}`.
    pub fn envelope(&self) -> Value {
        let (code, reason) = match self.kind {
            Kind::Validation => (400, "validationError"),
            Kind::Io => (500, "ioError"),
            Kind::Internal => (500, "internalError"),
            Kind::Usage => (400, "usageError"),
        };
        let mut inner =
            json!({"kind": self.kind, "code": code, "reason": reason, "message": self.message});
        if let Some(h) = &self.hint {
            inner["hint"] = json!(h);
        }
        json!({"error": inner})
    }
}
