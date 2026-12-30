//! Output helpers: JSON on stdout, diagnostics on stderr, envelopes for errors.

use rusalka_okf::envelope::{self, OkfError};
use serde::Serialize;
use serde_json::Value;

/// Result type for commands. `Ok(code)` is the exit status.
pub type CmdResult = Result<i32, OkfError>;

/// Print a value as indented JSON.
pub fn json<T: Serialize>(v: &T) -> CmdResult {
    match serde_json::to_string_pretty(v) {
        Ok(s) => {
            println!("{s}");
            Ok(envelope::exit::OK)
        }
        Err(e) => Err(OkfError::internal(format!("marshal: {e}"))),
    }
}

/// Print raw text.
pub fn text(s: &str) -> CmdResult {
    if s.ends_with('\n') {
        print!("{s}");
    } else {
        println!("{s}");
    }
    Ok(envelope::exit::OK)
}

/// Print an error envelope on stdout and a one-line diagnostic on stderr; return the exit code.
pub fn fail(e: &OkfError) -> i32 {
    let env: Value = e.envelope();
    println!("{}", serde_json::to_string_pretty(&env).unwrap_or_default());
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
