// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Validation reports as referrers: a JSON document with the OKF, AI-XF, LinkML and SHACL
//! findings of a bundle (the checks of `akb validate --aixf --linkml <schema> --shacl`), its
//! AI-XF conformance level, and the digest of the bundle manifest it describes. It is attached
//! to that manifest with `artifactType` [`ARTIFACT_TYPE_VALIDATION_REPORT`].
//!
//! The report is deterministic: findings are evaluated at the bundle's `generated` instant
//! (manifest.ai-xf.yaml), never the wall clock, unless the bundle declares none; the same
//! bundle and tool version always give the same bytes, so re-attaching is a no-op.

use std::collections::BTreeMap;
use std::path::Path;

use akb_aixf::conformance::conformance_level;
use akb_aixf::identity::AixfBundle;
use akb_okf::validate::{self, Finding, Report};
use akb_okf::{Instant, SpecVersion};
use bytes::Bytes;
use serde::{Deserialize, Serialize};

use crate::client::RegistryClient;
use crate::digest::Digest;
use crate::error::OciError;
use crate::reference::Reference;
use crate::referrers::{ArtifactFile, AttachRequest};
use crate::types::{ARTIFACT_TYPE_VALIDATION_REPORT, Descriptor, annotations as ann};

/// File name of the report layer (`org.opencontainers.image.title`).
pub const REPORT_FILE_NAME: &str = "validation-report.json";

/// Why a report could not be built.
#[derive(Debug, thiserror::Error)]
pub enum ReportError {
    /// The bundle could not be loaded.
    #[error("load bundle: {0}")]
    Load(#[from] akb_aixf::AixfError),
    /// The LinkML schema could not be loaded.
    #[error("LinkML schema: {0}")]
    Linkml(#[from] akb_linkml::LinkmlError),
    /// The RDF projection or SHACL run failed.
    #[error("SHACL: {0}")]
    Rdf(#[from] akb_rdf::RdfError),
}

/// The program that produced a report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportTool {
    /// `akb` or `akb-server`; also the referrer's `vnd.akb.report.producer` annotation.
    pub name: String,
    /// Its version.
    pub version: String,
}

/// The bundle a report describes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportBundle {
    /// Bundle manifest digest (the referrer's subject).
    pub digest: Digest,
    /// Namespace (manifest.ai-xf.yaml).
    pub namespace: Option<String>,
    /// Name (manifest.ai-xf.yaml).
    pub name: Option<String>,
}

/// Finding counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportCounts {
    /// Errors.
    pub errors: usize,
    /// Warnings.
    pub warnings: usize,
    /// Infos.
    pub infos: usize,
}

/// One AI-XF conformance requirement the bundle does not meet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unmet {
    /// Level the requirement belongs to.
    pub level: u8,
    /// Why it is not met.
    pub reason: String,
}

/// The findings of one checker.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReportSection {
    /// Counts.
    #[serde(flatten)]
    pub counts: ReportCounts,
    /// LinkML schema (`okf` or `aixf`), for the LinkML and SHACL sections.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// `sh:conforms`, for the SHACL section.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conforms: Option<bool>,
    /// Findings, sorted by path, line and rule.
    pub findings: Vec<Finding>,
}

impl ReportSection {
    fn of(mut r: Report) -> Self {
        r.sort();
        ReportSection {
            counts: ReportCounts {
                errors: r.errors,
                warnings: r.warnings,
                infos: r.infos,
            },
            schema: None,
            conforms: None,
            findings: r.findings,
        }
    }
}

/// The four checkers' sections.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReportSections {
    /// OKF rules (`akb_okf::validate`).
    pub okf: ReportSection,
    /// AI-XF rules (`akb_aixf::validate`).
    pub aixf: ReportSection,
    /// LinkML frontmatter validation (`akb_linkml::validate_bundle`).
    pub linkml: ReportSection,
    /// SHACL shapes generated from the LinkML schema (`akb_rdf::shacl`).
    pub shacl: ReportSection,
}

/// A validation report (`application/vnd.akb.validation-report.v1+json`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ValidationReport {
    /// Always [`ARTIFACT_TYPE_VALIDATION_REPORT`].
    pub schema: String,
    /// Producer.
    pub tool: ReportTool,
    /// The bundle.
    pub bundle: ReportBundle,
    /// The bundle's `generated` (manifest.ai-xf.yaml), when it declares one.
    pub generated_at: Option<String>,
    /// The instant findings were evaluated at: `generated_at`, else the caller's clock.
    pub evaluated_at: String,
    /// The root index's declared `okf_version`.
    pub okf_version: Option<String>,
    /// The spec generation whose severities apply.
    pub spec_version: SpecVersion,
    /// Highest AI-XF conformance level met (`None`: not even level 0).
    pub aixf_level: Option<u8>,
    /// Unmet AI-XF requirements.
    pub unmet: Vec<Unmet>,
    /// Totals over every section.
    pub summary: ReportSummaryCounts,
    /// Findings per checker.
    pub sections: ReportSections,
}

/// Totals of a report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportSummaryCounts {
    /// Counts.
    #[serde(flatten)]
    pub counts: ReportCounts,
    /// No errors.
    pub valid: bool,
}

fn register_rules() {
    akb_linkml::register_rules();
    akb_aixf::validate::register_rules();
    akb_rdf::shacl::register_rules();
    akb_ontology::register_rules();
}

/// Build the report of the bundle at `dir`, whose manifest digest is `subject`. Findings are
/// evaluated at the bundle's `generated`, else at `fallback_now`.
pub fn build_report(
    dir: impl AsRef<Path>,
    subject: &Digest,
    tool: ReportTool,
    fallback_now: Instant,
) -> Result<ValidationReport, ReportError> {
    register_rules();
    let bundle = AixfBundle::load(dir.as_ref())?;
    let generated_at = bundle.manifest.as_ref().and_then(|m| m.generated.clone());
    let now = generated_at
        .as_deref()
        .and_then(Instant::parse_lenient)
        .unwrap_or(fallback_now);
    let opts = validate::Options::at(now);
    let okf = validate::validate(&bundle.okf, opts);
    let v = okf
        .spec_version
        .unwrap_or_else(|| bundle.okf.spec_version());
    let aixf = akb_aixf::validate::validate(&bundle, opts);
    let level = conformance_level(&bundle);
    // The schema `--shacl` projects with (`Auto`): AI-XF when the bundle has a manifest.
    let projection_opts = akb_rdf::project::ProjectOptions::at(now);
    let mut projection = akb_rdf::project::project_bundle(&bundle.okf, &projection_opts)?;
    if let Ok(mgr) = akb_ontology::OntologyManager::open(&bundle.okf.root) {
        akb_ontology::enrich_projection(&mgr, &bundle.okf, &mut projection);
    }
    let schema = match projection.schema {
        akb_rdf::project::SchemaChoice::Aixf => "aixf",
        _ => "okf",
    };
    let mut view = akb_linkml::view_for(schema)?;
    view.add_declared_rels(&bundle.declared_rels);
    let linkml = akb_linkml::validate_bundle(&view, &bundle.okf, v);
    let shapes = akb_rdf::shacl::shapes_with_rels(&projection, &bundle.declared_rels)?;
    let shacl_run = akb_rdf::shacl::validate(&projection, &shapes)?;
    let mut shacl = Report {
        spec_version: Some(v),
        ..Default::default()
    };
    for f in akb_rdf::shacl::to_findings(&shacl_run) {
        shacl.add(v, &f.concept_id, &f.path, &f.rule, f.message, f.line);
    }
    let mut sections = ReportSections {
        okf: ReportSection::of(okf),
        aixf: ReportSection::of(aixf),
        linkml: ReportSection::of(linkml),
        shacl: ReportSection::of(shacl),
    };
    sections.linkml.schema = Some(schema.to_string());
    sections.shacl.schema = Some(schema.to_string());
    sections.shacl.conforms = Some(shacl_run.conforms);
    let mut total = ReportCounts::default();
    for s in [
        &sections.okf,
        &sections.aixf,
        &sections.linkml,
        &sections.shacl,
    ] {
        total.errors += s.counts.errors;
        total.warnings += s.counts.warnings;
        total.infos += s.counts.infos;
    }
    let m = bundle.manifest.as_ref();
    Ok(ValidationReport {
        schema: ARTIFACT_TYPE_VALIDATION_REPORT.to_string(),
        tool,
        bundle: ReportBundle {
            digest: subject.clone(),
            namespace: bundle.namespace.clone(),
            name: m.and_then(|m| m.name.clone()),
        },
        generated_at,
        evaluated_at: now.to_rfc3339(),
        okf_version: bundle.okf.metadata.okf_version.clone(),
        spec_version: v,
        aixf_level: level.level,
        unmet: level
            .unmet
            .into_iter()
            .map(|(level, reason)| Unmet { level, reason })
            .collect(),
        summary: ReportSummaryCounts {
            counts: total,
            valid: total.errors == 0,
        },
        sections,
    })
}

/// The `vnd.akb.report.aixf-level` value of a level.
pub fn level_annotation(level: Option<u8>) -> String {
    level.map_or_else(|| "none".to_string(), |l| l.to_string())
}

impl ValidationReport {
    /// The report document (compact JSON, fixed key order).
    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Annotations of the report referrer: `created` (the bundle's `generated`), the producer,
    /// and the totals and level, so a referrers list summarises the report without fetching
    /// it.
    pub fn annotations(&self) -> BTreeMap<String, String> {
        let mut a = BTreeMap::from([
            (ann::REPORT_PRODUCER.to_string(), self.tool.name.clone()),
            (
                ann::REPORT_ERRORS.to_string(),
                self.summary.counts.errors.to_string(),
            ),
            (
                ann::REPORT_WARNINGS.to_string(),
                self.summary.counts.warnings.to_string(),
            ),
            (
                ann::REPORT_AIXF_LEVEL.to_string(),
                level_annotation(self.aixf_level),
            ),
        ]);
        if let Some(g) = &self.generated_at {
            a.insert(ann::CREATED.to_string(), g.clone());
        }
        a
    }

    /// The referrer to attach: one layer holding the report.
    pub fn attach_request(&self) -> AttachRequest {
        AttachRequest {
            artifact_type: ARTIFACT_TYPE_VALIDATION_REPORT.to_string(),
            files: vec![ArtifactFile {
                name: REPORT_FILE_NAME.to_string(),
                media_type: ARTIFACT_TYPE_VALIDATION_REPORT.to_string(),
                bytes: Bytes::from(self.to_bytes()),
            }],
            annotations: self.annotations(),
        }
    }
}

/// The parts of a fetched report a consumer decides on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportVerdict {
    /// The report's referrer manifest digest.
    #[serde(default, skip_deserializing)]
    pub referrer: Option<Digest>,
    /// Producer.
    pub tool: ReportTool,
    /// The bundle it describes.
    pub bundle: ReportBundle,
    /// AI-XF conformance level.
    pub aixf_level: Option<u8>,
    /// Totals.
    pub summary: ReportSummaryCounts,
}

impl ReportVerdict {
    /// Why the report fails the thresholds (empty when it passes): more than `max_errors`
    /// errors, or a conformance level below `min_level`.
    pub fn failures(&self, max_errors: Option<usize>, min_level: Option<u8>) -> Vec<String> {
        let mut out = vec![];
        if let Some(max) = max_errors
            && self.summary.counts.errors > max
        {
            out.push(format!(
                "the report has {} error(s); at most {max} allowed",
                self.summary.counts.errors
            ));
        }
        if let Some(min) = min_level
            && self.aixf_level.is_none_or(|l| l < min)
        {
            out.push(format!(
                "the report gives AI-XF conformance level {}; at least {min} required",
                level_annotation(self.aixf_level)
            ));
        }
        out
    }
}

/// Fetch the report referrer `referrer` of the bundle `subject` (pinned by digest) and verify
/// it: the manifest digest, its `subject`, the report layer's digest and size, the document's
/// schema, and that it describes `subject`.
pub async fn fetch_validation_report(
    client: &RegistryClient,
    subject: &Reference,
    referrer: &Descriptor,
) -> Result<ReportVerdict, OciError> {
    let want = subject
        .digest
        .as_ref()
        .ok_or_else(|| OciError::Invalid("the report subject is not pinned by digest".into()))?;
    let fetched = client.fetch_artifact(subject, &referrer.digest).await?;
    let invalid = |m: String| OciError::Invalid(format!("report {}: {m}", referrer.digest));
    if fetched.manifest.subject.as_ref().map(|s| &s.digest) != Some(want) {
        return Err(invalid(format!("its manifest's subject is not {want}")));
    }
    if fetched.manifest.referrer_artifact_type() != ARTIFACT_TYPE_VALIDATION_REPORT {
        return Err(invalid(format!(
            "artifact type {}",
            fetched.manifest.referrer_artifact_type()
        )));
    }
    let (_, bytes) = fetched
        .layers
        .iter()
        .find(|(d, _)| d.media_type == ARTIFACT_TYPE_VALIDATION_REPORT)
        .ok_or_else(|| invalid(format!("no {ARTIFACT_TYPE_VALIDATION_REPORT} layer")))?;
    let doc: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| invalid(format!("not JSON: {e}")))?;
    if doc.get("schema").and_then(|s| s.as_str()) != Some(ARTIFACT_TYPE_VALIDATION_REPORT) {
        return Err(invalid(format!(
            "`schema` is not {ARTIFACT_TYPE_VALIDATION_REPORT}"
        )));
    }
    let mut verdict: ReportVerdict =
        serde_json::from_value(doc).map_err(|e| invalid(format!("unreadable: {e}")))?;
    if verdict.bundle.digest != *want {
        return Err(invalid(format!(
            "it describes {}, not {want}",
            verdict.bundle.digest
        )));
    }
    verdict.referrer = Some(fetched.digest);
    Ok(verdict)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn testdata(p: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata")
            .join(p)
    }

    fn tool() -> ReportTool {
        ReportTool {
            name: "akb".into(),
            version: "0.0.0-test".into(),
        }
    }

    #[test]
    fn reports_are_pinned_to_generated_and_deterministic() {
        let dir = testdata("aixf-federation/data-eng");
        let d = Digest::of(crate::digest::Algorithm::Sha512, b"manifest");
        let a = build_report(&dir, &d, tool(), Instant::now()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let b = build_report(&dir, &d, tool(), Instant::from_millis(0)).unwrap();
        assert_eq!(a.to_bytes(), b.to_bytes());
        assert_eq!(a.generated_at.as_deref(), Some("2026-09-26T09:00:00Z"));
        assert_eq!(a.bundle.namespace.as_deref(), Some("data-eng"));
        assert_eq!(a.bundle.digest, d);
        assert_eq!(a.sections.linkml.schema.as_deref(), Some("aixf"));
        assert!(a.sections.shacl.conforms.is_some());
        let s = &a.sections;
        assert_eq!(
            a.summary.counts.errors,
            s.okf.counts.errors
                + s.aixf.counts.errors
                + s.linkml.counts.errors
                + s.shacl.counts.errors
        );
        let ann_map = a.annotations();
        assert_eq!(ann_map[ann::CREATED], "2026-09-26T09:00:00Z");
        assert_eq!(ann_map[ann::REPORT_PRODUCER], "akb");
        assert_eq!(
            ann_map[ann::REPORT_AIXF_LEVEL],
            level_annotation(a.aixf_level)
        );
        // The document reads back as a verdict.
        let v: ReportVerdict = serde_json::from_slice(&a.to_bytes()).unwrap();
        assert_eq!(v.bundle.digest, d);
        assert_eq!(v.summary, a.summary);
        assert_eq!(v.aixf_level, a.aixf_level);
        let req = a.attach_request();
        assert_eq!(req.artifact_type, ARTIFACT_TYPE_VALIDATION_REPORT);
        assert_eq!(req.files[0].bytes.as_ref(), a.to_bytes().as_slice());
    }

    #[test]
    fn verdict_thresholds() {
        let v = ReportVerdict {
            referrer: None,
            tool: tool(),
            bundle: ReportBundle {
                digest: Digest::sha256(b"x"),
                namespace: None,
                name: None,
            },
            aixf_level: Some(1),
            summary: ReportSummaryCounts {
                counts: ReportCounts {
                    errors: 2,
                    warnings: 0,
                    infos: 0,
                },
                valid: false,
            },
        };
        assert!(v.failures(None, None).is_empty());
        assert!(v.failures(Some(2), Some(1)).is_empty());
        assert_eq!(v.failures(Some(0), None).len(), 1);
        assert_eq!(v.failures(None, Some(2)).len(), 1);
        let none = ReportVerdict {
            aixf_level: None,
            ..v
        };
        assert_eq!(none.failures(None, Some(0)).len(), 1);
    }
}
