//! Extension tools (AI-XF, LinkML, SPARQL/SHACL, ontology, memory).

use rusalka_okf::envelope::OkfError;
use rusalka_okf::{validate, Bundle};

use crate::tools::Entry;

pub(crate) fn tools() -> Vec<Entry> {
    let mut v = vec![];
    v.extend(crate::memory_tools::tools());
    v
}

/// Merge AI-XF findings into an OKF report.
pub fn aixf_checks(_b: &Bundle, _opts: validate::Options, _r: &mut validate::Report) -> Result<(), OkfError> {
    Ok(())
}
