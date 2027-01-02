// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Output helpers: JSON on stdout, diagnostics on stderr, envelopes for errors.
//!
//! Every write to stdout goes through [`stdout`], which treats a closed pipe (`akb schema |
//! head`) as the reader having had enough instead of panicking like `print!`.

use std::io::Write;

use akb_okf::envelope::{self, OkfError};
use serde::Serialize;
use serde_json::Value;

/// Result type for commands. `Ok(code)` is the exit status.
pub type CmdResult = Result<i32, OkfError>;

/// Write `s` to stdout. A reader that closed the pipe is not an error; other failures are I/O
/// errors.
fn stdout(s: &str) -> Result<(), OkfError> {
    let mut out = std::io::stdout().lock();
    match out.write_all(s.as_bytes()).and_then(|()| out.flush()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
            Err(OkfError::io(format!("write stdout: {e}")))
        }
        _ => Ok(()),
    }
}

/// Print a value as indented JSON.
pub fn json<T: Serialize>(v: &T) -> CmdResult {
    match serde_json::to_string_pretty(v) {
        Ok(s) => {
            stdout(&format!("{s}\n"))?;
            Ok(envelope::exit::OK)
        }
        Err(e) => Err(OkfError::internal(format!("marshal: {e}"))),
    }
}

/// Print raw text.
pub fn text(s: &str) -> CmdResult {
    if s.ends_with('\n') {
        stdout(s)?;
    } else {
        stdout(&format!("{s}\n"))?;
    }
    Ok(envelope::exit::OK)
}

/// Print an error envelope on stdout and a one-line diagnostic on stderr; return the exit code.
pub fn fail(e: &OkfError) -> i32 {
    let env: Value = e.envelope();
    let _ = stdout(&format!(
        "{}\n",
        serde_json::to_string_pretty(&env).unwrap_or_default()
    ));
    eprintln!(
        "error[{}]: {}",
        serde_json::to_value(e.kind)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default(),
        e.message
    );
    if let Some(h) = &e.hint {
        eprintln!("hint: {h}");
    }
    e.exit_code()
}
