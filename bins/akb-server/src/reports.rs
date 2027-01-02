// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! `--attach-reports`: the server attaches a validation report to every AI-XF bundle pushed to
//! it, as a referrer of the bundle manifest (`application/vnd.akb.validation-report.v1+json`,
//! `vnd.akb.report.producer: akb-server`). The report is built from the bundle the federation
//! index unpacked, with the same checks as `akb push --attach-report`.

use akb_oci::digest::Digest;
use akb_oci::referrers::{add_to_referrers_index, build_artifact, referrers_tag};
use akb_oci::report::{ReportTool, build_report};
use akb_oci::types::{
    ARTIFACT_TYPE_VALIDATION_REPORT, Descriptor, EMPTY_JSON, ImageIndex, MEDIA_TYPE_IMAGE_INDEX,
    MEDIA_TYPE_IMAGE_MANIFEST, annotations as ann,
};
use akb_okf::Instant;
use bytes::Bytes;

use crate::registry::referrer_list;
use crate::state::AppState;

/// The `vnd.akb.report.producer` of reports this server attaches.
pub const PRODUCER: &str = "akb-server";

/// Build and store the validation report of the AI-XF bundle `subject` in `repo`. Returns
/// `None` when this server already attached one. The caller holds the garbage-collection
/// read lock (manifest PUT). Without the referrers API (`--disable-referrers-api`), the
/// referrers tag index is updated too, so clients falling back to it find the report.
pub async fn attach_report(
    state: &AppState,
    repo: &str,
    subject: &Descriptor,
) -> anyhow::Result<Option<Digest>> {
    let existing = referrer_list(
        state,
        repo,
        &subject.digest,
        Some(ARTIFACT_TYPE_VALIDATION_REPORT),
    )
    .await?;
    if existing
        .iter()
        .any(|d| d.annotation(ann::REPORT_PRODUCER) == Some(PRODUCER))
    {
        return Ok(None);
    }
    let dir = state.federation.bundle_dir(&subject.digest);
    let digest = subject.digest.clone();
    let report = tokio::task::spawn_blocking(move || {
        build_report(
            &dir,
            &digest,
            ReportTool {
                name: PRODUCER.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
            },
            Instant::now(),
        )
    })
    .await??;
    let built = build_artifact(subject, &report.attach_request())?;
    let storage = state.storage.as_ref();
    let empty = Digest::sha256(EMPTY_JSON);
    if storage.blob_size(&empty).await?.is_none() {
        storage
            .blob_put(&empty, Bytes::from_static(EMPTY_JSON))
            .await?;
    }
    storage.link_blob(repo, &empty).await?;
    for (l, bytes) in &built.blobs {
        if storage.blob_size(&l.digest).await?.is_none() {
            storage.blob_put(&l.digest, bytes.clone()).await?;
        }
        storage.link_blob(repo, &l.digest).await?;
    }
    storage
        .manifest_put(
            repo,
            &built.digest,
            MEDIA_TYPE_IMAGE_MANIFEST,
            built.bytes.clone(),
        )
        .await?;
    storage
        .referrer_add(repo, &subject.digest, &built.digest)
        .await?;
    if state.config.disable_referrers_api {
        let entry = akb_oci::referrers::referrer_descriptor(
            &built.manifest,
            built.digest.clone(),
            built.bytes.len() as u64,
        );
        add_to_referrers_tag(state, repo, &subject.digest, entry).await?;
    }
    metrics::counter!("akb_reports_attached_total").increment(1);
    Ok(Some(built.digest))
}

/// Add `entry` to the referrers tag index of `subject` (the referrers tag schema).
async fn add_to_referrers_tag(
    state: &AppState,
    repo: &str,
    subject: &Digest,
    entry: Descriptor,
) -> anyhow::Result<()> {
    let storage = state.storage.as_ref();
    let tag = referrers_tag(subject);
    let current = match storage.tag_get(repo, &tag).await? {
        Some(d) => match storage.manifest_get(repo, &d).await? {
            Some((media_type, bytes)) if media_type == MEDIA_TYPE_IMAGE_INDEX => {
                Some(serde_json::from_slice::<ImageIndex>(&bytes)?)
            }
            Some((media_type, _)) => {
                anyhow::bail!("referrers tag {tag} holds {media_type}, not an image index")
            }
            None => None,
        },
        None => None,
    };
    if let Some(index) = add_to_referrers_index(current, entry) {
        let bytes = Bytes::from(serde_json::to_vec(&index)?);
        let d = Digest::sha256(&bytes);
        storage
            .manifest_put(repo, &d, MEDIA_TYPE_IMAGE_INDEX, bytes)
            .await?;
        storage.tag_put(repo, &tag, &d).await?;
    }
    Ok(())
}
