// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! OCI Distribution error responses: `{"errors": [{"code", "message", "detail"}]}` with the
//! spec's codes, and AI-XF API envelopes.

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

/// Error codes of the OCI Distribution Spec ("Error Codes").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    /// Blob unknown to registry.
    BlobUnknown,
    /// Blob upload invalid.
    BlobUploadInvalid,
    /// Blob upload unknown to registry.
    BlobUploadUnknown,
    /// Provided digest did not match uploaded content.
    DigestInvalid,
    /// Manifest references a manifest or blob unknown to registry.
    ManifestBlobUnknown,
    /// Manifest invalid.
    ManifestInvalid,
    /// Manifest unknown to registry.
    ManifestUnknown,
    /// Invalid repository name.
    NameInvalid,
    /// Repository name not known to registry.
    NameUnknown,
    /// Provided length did not match content length.
    SizeInvalid,
    /// Authentication required.
    Unauthorized,
    /// Requested access to the resource is denied.
    Denied,
    /// The operation is unsupported.
    Unsupported,
    /// Too many requests.
    TooManyRequests,
}

impl Code {
    /// Wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Code::BlobUnknown => "BLOB_UNKNOWN",
            Code::BlobUploadInvalid => "BLOB_UPLOAD_INVALID",
            Code::BlobUploadUnknown => "BLOB_UPLOAD_UNKNOWN",
            Code::DigestInvalid => "DIGEST_INVALID",
            Code::ManifestBlobUnknown => "MANIFEST_BLOB_UNKNOWN",
            Code::ManifestInvalid => "MANIFEST_INVALID",
            Code::ManifestUnknown => "MANIFEST_UNKNOWN",
            Code::NameInvalid => "NAME_INVALID",
            Code::NameUnknown => "NAME_UNKNOWN",
            Code::SizeInvalid => "SIZE_INVALID",
            Code::Unauthorized => "UNAUTHORIZED",
            Code::Denied => "DENIED",
            Code::Unsupported => "UNSUPPORTED",
            Code::TooManyRequests => "TOOMANYREQUESTS",
        }
    }
}

/// A registry error response (boxed: handlers return it on every error path).
#[derive(Debug, Clone)]
pub struct RegistryError(Box<RegistryErrorBody>);

/// The parts of a [`RegistryError`].
#[derive(Debug, Clone)]
pub struct RegistryErrorBody {
    /// HTTP status.
    pub status: StatusCode,
    /// Spec code.
    pub code: Code,
    /// Message.
    pub message: String,
    /// Detail (any JSON).
    pub detail: Value,
    /// Extra response headers.
    pub headers: Vec<(header::HeaderName, HeaderValue)>,
}

impl RegistryError {
    /// An error with this status, code and message.
    pub fn new(status: StatusCode, code: Code, message: impl Into<String>) -> Self {
        RegistryError(Box::new(RegistryErrorBody {
            status,
            code,
            message: message.into(),
            detail: Value::Null,
            headers: vec![],
        }))
    }

    /// The message.
    pub fn message(&self) -> &str {
        &self.0.message
    }

    /// The HTTP status.
    pub fn status(&self) -> StatusCode {
        self.0.status
    }

    /// Attach a detail value.
    pub fn detail(mut self, detail: Value) -> Self {
        self.0.detail = detail;
        self
    }

    /// Attach a response header.
    pub fn header(mut self, name: header::HeaderName, value: &str) -> Self {
        if let Ok(v) = HeaderValue::from_str(value) {
            self.0.headers.push((name, v));
        }
        self
    }

    /// 500 for storage failures.
    pub fn internal(e: impl std::fmt::Display) -> Self {
        tracing::error!(error = %e, "storage failure");
        RegistryError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            Code::Unsupported,
            format!("internal error: {e}"),
        )
    }
}

impl From<std::io::Error> for RegistryError {
    fn from(e: std::io::Error) -> Self {
        RegistryError::internal(e)
    }
}

impl IntoResponse for RegistryError {
    fn into_response(self) -> Response {
        let e = *self.0;
        let body = json!({"errors": [{"code": e.code.as_str(), "message": e.message, "detail": e.detail}]});
        let mut resp = (e.status, axum::Json(body)).into_response();
        for (k, v) in e.headers {
            resp.headers_mut().insert(k, v);
        }
        resp
    }
}

/// An AI-XF API error: the CLI's `{"error": {kind, code, reason, message, hint?}}` envelope.
#[derive(Debug, Clone)]
pub struct ApiError {
    /// HTTP status.
    pub status: StatusCode,
    /// Envelope.
    pub error: akb_okf::envelope::OkfError,
}

impl ApiError {
    /// 404 with a validation envelope.
    pub fn not_found(msg: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::NOT_FOUND,
            error: akb_okf::envelope::OkfError::validation(msg),
        }
    }

    /// 400 with a usage envelope.
    pub fn bad_request(msg: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::BAD_REQUEST,
            error: akb_okf::envelope::OkfError::usage(msg),
        }
    }

    /// 500 with an internal envelope (storage failures).
    pub fn internal(msg: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            error: akb_okf::envelope::OkfError::internal(msg),
        }
    }

    /// Attach a hint.
    pub fn hint(mut self, h: impl Into<String>) -> Self {
        self.error = self.error.with_hint(h);
        self
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut env = self.error.envelope();
        env["error"]["code"] = json!(self.status.as_u16());
        (self.status, axum::Json(env)).into_response()
    }
}
