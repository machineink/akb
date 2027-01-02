// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `Bundle.fromLayer`: a bundle read from an akb OCI bundle layer (tar+gzip, as packed by
//! `akb push` / `akb_oci::pack_bundle`), entirely in memory.
//!
//! The layer is untrusted: absolute paths, `..`, backslashes and NUL bytes in paths are
//! refused, as are symbolic and hard links, devices, FIFOs and other entry types, and the
//! decompressed stream is bounded by [`LayerLimits`]. PAX extension headers are skipped; GNU
//! long names are read. A path that occurs twice keeps its last entry, as when unpacking to
//! disk.

use std::collections::BTreeMap;
use std::io::Read;

use flate2::read::GzDecoder;
use wasm_bindgen::prelude::*;

use crate::WasmBundle;

/// Limits applied while reading a layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LayerLimits {
    /// Maximum total bytes of file contents.
    pub max_content_bytes: u64,
    /// Maximum number of archive entries (files, directories, extension headers).
    pub max_entries: usize,
}

/// The limits `Bundle.fromLayer` uses: 256 MiB of file contents, 100 000 entries.
pub(crate) const LAYER_LIMITS: LayerLimits = LayerLimits {
    max_content_bytes: 256 << 20,
    max_entries: 100_000,
};

/// Normalise an archive path: `./` and empty components dropped; absolute paths, `..`,
/// backslashes and NUL refused. `Ok(None)` for the archive root itself.
fn entry_path(raw: &str) -> Result<Option<String>, String> {
    if raw.contains('\\') || raw.contains('\0') {
        return Err(format!(
            "refusing archive entry {raw:?}: backslash or NUL in path"
        ));
    }
    if raw.starts_with('/') {
        return Err(format!("refusing archive entry {raw:?}: absolute path"));
    }
    let mut parts = vec![];
    for part in raw.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                return Err(format!(
                    "refusing archive entry {raw:?}: `..` leaves the bundle"
                ));
            }
            p => parts.push(p),
        }
    }
    Ok((!parts.is_empty()).then(|| parts.join("/")))
}

/// Read the regular files of a tar+gzip layer: bundle-relative path to text (`None` for
/// files that are not UTF-8), sorted by path.
pub(crate) fn read_layer(
    bytes: &[u8],
    limits: LayerLimits,
) -> Result<Vec<(String, Option<String>)>, String> {
    let io_err = |e: std::io::Error| format!("not a tar+gzip bundle layer: {e}");
    // Bound the decompressed stream: content plus headers and padding.
    let cap = limits
        .max_content_bytes
        .saturating_add((limits.max_entries as u64 + 2).saturating_mul(3 * 512));
    let mut archive = tar::Archive::new(GzDecoder::new(bytes).take(cap));
    let mut files: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut content_bytes = 0u64;
    for (count, entry) in archive.entries().map_err(io_err)?.enumerate() {
        let mut entry = entry.map_err(io_err)?;
        if count >= limits.max_entries {
            return Err(format!(
                "layer exceeds the limit: more than {} entries",
                limits.max_entries
            ));
        }
        let kind = entry.header().entry_type();
        if matches!(
            kind,
            tar::EntryType::XGlobalHeader | tar::EntryType::XHeader
        ) {
            continue;
        }
        let raw = String::from_utf8_lossy(&entry.path_bytes()).to_string();
        let Some(path) = entry_path(&raw)? else {
            continue;
        };
        let refuse = |reason: &str| format!("refusing archive entry {raw:?}: {reason}");
        match kind {
            tar::EntryType::Directory => {}
            tar::EntryType::Regular | tar::EntryType::Continuous => {
                let size = entry.header().size().map_err(io_err)?;
                if content_bytes.saturating_add(size) > limits.max_content_bytes {
                    return Err(format!(
                        "layer exceeds the limit: more than {} bytes of content",
                        limits.max_content_bytes
                    ));
                }
                let mut data = Vec::with_capacity(size as usize);
                entry.read_to_end(&mut data).map_err(io_err)?;
                content_bytes += data.len() as u64;
                files.insert(path, String::from_utf8(data).ok());
            }
            tar::EntryType::Symlink => return Err(refuse("symbolic link")),
            tar::EntryType::Link => return Err(refuse("hard link")),
            tar::EntryType::Char | tar::EntryType::Block => return Err(refuse("device file")),
            tar::EntryType::Fifo => return Err(refuse("FIFO")),
            other => return Err(refuse(&format!("unsupported entry type {other:?}"))),
        }
    }
    Ok(files.into_iter().collect())
}

#[wasm_bindgen(js_class = Bundle)]
impl WasmBundle {
    /// Build from an akb OCI bundle layer (`application/vnd.oci.image.layer.v1.tar+gzip`, as
    /// `akb push` packs it). Files that are not UTF-8 become assets. Throws on a malformed
    /// layer, a refused entry (absolute path, `..`, link, device, FIFO) or a layer over the
    /// limits (256 MiB of content, 100 000 entries).
    #[wasm_bindgen(js_name = fromLayer)]
    pub fn from_layer(bytes: &[u8], root: Option<String>) -> Result<WasmBundle, JsError> {
        let files = read_layer(bytes, LAYER_LIMITS).map_err(|e| JsError::new(&e))?;
        Ok(WasmBundle::from_pairs(files, root))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;

    fn write(root: &std::path::Path, rel: &str, s: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }

    /// A raw tar+gzip with one entry, bypassing the `tar` crate's path checks.
    fn raw_archive(name: &str, kind: tar::EntryType, link: Option<&str>) -> Vec<u8> {
        let mut h = tar::Header::new_gnu();
        {
            let gnu = h.as_gnu_mut().unwrap();
            gnu.name[..name.len()].copy_from_slice(name.as_bytes());
            if let Some(l) = link {
                gnu.linkname[..l.len()].copy_from_slice(l.as_bytes());
            }
        }
        h.set_entry_type(kind);
        h.set_mode(0o644);
        let regular = kind == tar::EntryType::Regular;
        h.set_size(if regular { 2 } else { 0 });
        h.set_cksum();
        let mut tarbytes = h.as_bytes().to_vec();
        if regular {
            let mut block = vec![0u8; 512];
            block[..2].copy_from_slice(b"hi");
            tarbytes.extend(block);
        }
        tarbytes.extend(vec![0u8; 1024]);
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&tarbytes).unwrap();
        gz.finish().unwrap()
    }

    #[test]
    fn read_layer_reads_a_packed_bundle() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "index.md", "---\nokf_version: \"0.3\"\n---\n");
        write(
            dir.path(),
            "notes/a.md",
            "---\ntype: Note\n---\nSee [b](b.md).\n",
        );
        write(dir.path(), "notes/b.md", "---\ntype: Note\n---\nB\n");
        write(dir.path(), ".okf/ontology.yaml", "ontologies: []\n");
        std::fs::write(dir.path().join("logo.bin"), [0xff, 0xfe, 0x00]).unwrap();
        let packed = akb_oci::pack::pack_bundle(dir.path()).unwrap();
        let files = read_layer(&packed.layer_bytes, LAYER_LIMITS).unwrap();
        let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(
            paths,
            [
                ".okf/ontology.yaml",
                "index.md",
                "logo.bin",
                "notes/a.md",
                "notes/b.md"
            ]
        );
        assert_eq!(files[2].1, None, "non-UTF-8 files become assets");
        let b = WasmBundle::from_pairs(files, None);
        let ids: Vec<&str> = b.inner.concepts.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["notes/a", "notes/b"]);
    }

    #[test]
    fn knowledge_layer_reads_like_the_directory() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../knowledge");
        let packed = akb_oci::pack::pack_bundle(&dir).unwrap();
        let b =
            WasmBundle::from_pairs(read_layer(&packed.layer_bytes, LAYER_LIMITS).unwrap(), None);
        let on_disk = akb_okf::fs::load(&dir).unwrap();
        let ids = |b: &akb_okf::Bundle| b.concepts.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&b.inner), ids(&on_disk));
        let aixf = crate::ext::aixf_of(&b);
        assert_eq!(aixf.namespace.as_deref(), Some("akb"));
        let h = crate::type_hierarchy::type_hierarchy(&aixf, &b.files);
        let sources = h["sources"].as_array().unwrap();
        assert!(sources.len() >= 7, "{sources:?}");
        assert!(
            sources.iter().all(|s| s["triples"].is_number()),
            "{sources:?}"
        );
        let term = h["types"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["type"] == "Term")
            .unwrap();
        assert_eq!(
            term["classIri"],
            "http://www.w3.org/2004/02/skos/core#Concept"
        );
        assert_eq!(term["classSource"], "ontology-registry");
    }

    #[test]
    fn read_layer_refuses_traversal_links_and_devices() {
        let cases = [
            ("../evil.md", tar::EntryType::Regular, None),
            ("a/../../evil.md", tar::EntryType::Regular, None),
            ("/etc/evil.md", tar::EntryType::Regular, None),
            ("a\\evil.md", tar::EntryType::Regular, None),
            ("link.md", tar::EntryType::Symlink, Some("/etc/passwd")),
            ("hard.md", tar::EntryType::Link, Some("index.md")),
            ("dev", tar::EntryType::Char, None),
            ("fifo", tar::EntryType::Fifo, None),
        ];
        for (name, kind, link) in cases {
            let err = read_layer(&raw_archive(name, kind, link), LAYER_LIMITS).unwrap_err();
            assert!(err.starts_with("refusing archive entry"), "{name}: {err}");
        }
        let ok = read_layer(
            &raw_archive("./a/./b.md", tar::EntryType::Regular, None),
            LAYER_LIMITS,
        )
        .unwrap();
        assert_eq!(ok, [("a/b.md".to_string(), Some("hi".to_string()))]);
    }

    #[test]
    fn read_layer_enforces_limits_and_rejects_garbage() {
        let bytes = raw_archive("a.md", tar::EntryType::Regular, None);
        let small = LayerLimits {
            max_content_bytes: 1,
            max_entries: 10,
        };
        assert!(read_layer(&bytes, small).unwrap_err().contains("limit"));
        let few = LayerLimits {
            max_content_bytes: 1 << 20,
            max_entries: 0,
        };
        assert!(read_layer(&bytes, few).unwrap_err().contains("limit"));
        assert!(
            read_layer(b"not gzip", LAYER_LIMITS)
                .unwrap_err()
                .starts_with("not a tar+gzip")
        );
    }
}
