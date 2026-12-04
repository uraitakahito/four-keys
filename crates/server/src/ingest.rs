//! 取り込み: PutChanges・PutReleases・PutImageVersions・PutDeploymentCommits・PutSyncRun・GetSyncState。
//! CLI の four-keys sync が、GitHub と手元の git から読んで送る（server は秘密を持たない）。
use std::sync::Arc;

use four_keys_core::change::issue_key;
use four_keys_sdk::error::{
    GetSyncStateError, PutChangesError, PutDeploymentCommitsError, PutImageVersionsError,
    PutReleasesError, PutSyncRunError,
};
use four_keys_sdk::input::{
    GetSyncStateInput, PutChangesInput, PutDeploymentCommitsInput, PutImageVersionsInput,
    PutReleasesInput, PutSyncRunInput,
};
use four_keys_sdk::model::SyncRun;
use four_keys_sdk::output::{
    GetSyncStateOutput, PutChangesOutput, PutDeploymentCommitsOutput, PutImageVersionsOutput,
    PutReleasesOutput, PutSyncRunOutput,
};

use crate::db::{Db, NewChange, NewRelease, SyncRunRow};
use crate::errors::Failure;

/// repo が在るかを見て、名を返す。
async fn known_repo(db: &Db, operation: &str, owner: &str, name: &str) -> Result<String, Failure> {
    let repo = format!("{owner}/{name}");
    match db
        .repo(&repo)
        .await
        .map_err(|e| Failure::db(operation, e))?
    {
        Some(_) => Ok(repo),
        None => Err(Failure::NotFound(format!(
            "repo {repo} は無い（four-keys repo add で足す）"
        ))),
    }
}

fn count(n: i64) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

pub async fn put_changes(
    db: Arc<Db>,
    input: PutChangesInput,
) -> Result<PutChangesOutput, PutChangesError> {
    let repo = known_repo(&db, "PutChanges", &input.owner, &input.name).await?;
    let mut changes = Vec::with_capacity(input.changes.len());
    for c in input.changes {
        let time = |name: &str, t: &aws_smithy_types::DateTime| {
            crate::stored_time(&format!("PR #{} の {name}", c.number), t).map_err(Failure::Invalid)
        };
        changes.push(NewChange {
            number: c.number,
            issue_key: issue_key(&c.title, &c.head_ref),
            first_commit_at: c
                .first_commit_at
                .as_ref()
                .map(|t| time("firstCommitAt", t))
                .transpose()?,
            created_at: time("createdAt", &c.created_at)?,
            first_review_at: c
                .first_review_at
                .as_ref()
                .map(|t| time("firstReviewAt", t))
                .transpose()?,
            merged_at: time("mergedAt", &c.merged_at)?,
            title: c.title,
            author: c.author,
            is_bot: c.is_bot,
            head_ref: c.head_ref,
            merge_sha: c.merge_sha,
        });
    }
    let (added, known) = db
        .put_changes(&repo, &changes)
        .await
        .map_err(|e| Failure::write("PutChanges", e))?;
    Ok(PutChangesOutput {
        added: count(added),
        known: count(known),
    })
}

pub async fn put_releases(
    db: Arc<Db>,
    input: PutReleasesInput,
) -> Result<PutReleasesOutput, PutReleasesError> {
    let repo = known_repo(&db, "PutReleases", &input.owner, &input.name).await?;
    let mut releases = Vec::with_capacity(input.releases.len());
    for r in input.releases {
        releases.push(NewRelease {
            published_at: crate::stored_time(
                &format!("release {} の publishedAt", r.tag),
                &r.published_at,
            )
            .map_err(Failure::Invalid)?,
            tag: r.tag,
            sha: r.sha,
        });
    }
    let (added, known) = db
        .put_releases(&repo, &releases)
        .await
        .map_err(|e| Failure::write("PutReleases", e))?;
    Ok(PutReleasesOutput {
        added: count(added),
        known: count(known),
    })
}

pub async fn put_image_versions(
    db: Arc<Db>,
    input: PutImageVersionsInput,
) -> Result<PutImageVersionsOutput, PutImageVersionsError> {
    let repo = known_repo(&db, "PutImageVersions", &input.owner, &input.name).await?;
    // 版は、ほかの書く操作と同じく core で読み、頭に v を付けて残す（読めない版は断る。review-25 の提案 1）。
    let versions = input
        .versions
        .into_iter()
        .map(|v| {
            let version = crate::normalized(Some(&v.version))?.unwrap_or(v.version);
            Ok((v.digest, version))
        })
        .collect::<Result<Vec<(String, String)>, String>>()
        .map_err(Failure::Invalid)?;
    let (added, known, conflicts) = db
        .put_image_versions(&repo, &versions)
        .await
        .map_err(|e| Failure::write("PutImageVersions", e))?;
    Ok(PutImageVersionsOutput {
        added: count(added),
        known: count(known),
        conflicts: count(conflicts),
    })
}

pub async fn put_deployment_commits(
    db: Arc<Db>,
    input: PutDeploymentCommitsInput,
) -> Result<PutDeploymentCommitsOutput, PutDeploymentCommitsError> {
    let (added, known) = db
        .put_deployment_commits(&input.id, &input.shas)
        .await
        .map_err(|e| Failure::write("PutDeploymentCommits", e))?;
    Ok(PutDeploymentCommitsOutput {
        added: count(added),
        known: count(known),
    })
}

pub async fn put_sync_run(
    db: Arc<Db>,
    input: PutSyncRunInput,
) -> Result<PutSyncRunOutput, PutSyncRunError> {
    let repo = known_repo(&db, "PutSyncRun", &input.owner, &input.name).await?;
    let started_at =
        crate::stored_time("startedAt", &input.started_at).map_err(Failure::Invalid)?;
    let finished_at =
        crate::stored_time("finishedAt", &input.finished_at).map_err(Failure::Invalid)?;
    if finished_at < started_at {
        return Err(Failure::Invalid("finishedAt が startedAt より前".to_owned()).into());
    }
    db.put_sync_run(
        &SyncRunRow {
            kind: input.kind,
            cursor: input.cursor,
            started_at,
            finished_at,
            result: input.summary,
        },
        &repo,
    )
    .await
    .map_err(|e| Failure::write("PutSyncRun", e))?;
    Ok(PutSyncRunOutput {})
}

pub async fn get_sync_state(
    db: Arc<Db>,
    input: GetSyncStateInput,
) -> Result<GetSyncStateOutput, GetSyncStateError> {
    let repo = known_repo(&db, "GetSyncState", &input.owner, &input.name).await?;
    let rows = db
        .sync_state(&repo)
        .await
        .map_err(|e| Failure::db("GetSyncState", e))?;
    let runs = rows
        .into_iter()
        .map(|r| {
            Ok(SyncRun {
                kind: r.kind,
                cursor: r.cursor,
                started_at: crate::datetime(&r.started_at)?,
                finished_at: crate::datetime(&r.finished_at)?,
                summary: r.result,
            })
        })
        .collect::<Result<Vec<_>, String>>()
        .map_err(|e| Failure::data("GetSyncState", &e))?;
    Ok(GetSyncStateOutput { runs })
}
