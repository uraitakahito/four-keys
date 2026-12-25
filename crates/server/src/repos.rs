//! PutRepo・ListRepos: 計測対象のリポジトリ。
use std::sync::Arc;

use four_keys_sdk::error::{ListReposError, PutRepoError};
use four_keys_sdk::input::{ListReposInput, PutRepoInput};
use four_keys_sdk::model::Repo;
use four_keys_sdk::output::{ListReposOutput, PutRepoOutput};

use crate::db::{Db, NewRepo, RepoRow};
use crate::errors::Failure;

pub async fn put_repo(db: Arc<Db>, input: PutRepoInput) -> Result<PutRepoOutput, PutRepoError> {
    let name = format!("{}/{}", input.owner, input.name);
    let recording_since = input
        .recording_since
        .as_ref()
        .map(|t| crate::stored_time("recordingSince", t))
        .transpose()
        .map_err(Failure::Invalid)?;
    if input.deploy_from == "container" && input.image.is_none() {
        return Err(Failure::Invalid(
            "deployFrom が container の repo には image が要る（起こし直しの image の名から repo を引くため）".to_owned(),
        )
        .into());
    }
    if let Some(image) = &input.image {
        let last = image.rsplit('/').next().unwrap_or(image);
        if image.contains('@') || last.contains(':') || image.ends_with('/') || !image.contains('/')
        {
            return Err(Failure::Invalid(format!(
                "image は tag も digest も無い名（ghcr.io/<owner>/<名>）で書く: {image}"
            ))
            .into());
        }
    }
    let mut aliases = input.image_aliases.unwrap_or_default();
    if let Some(bad) = aliases.iter().find(|a| a.contains(['/', ':', '@'])) {
        return Err(Failure::Invalid(format!(
            "前の名は image の名の最後の部分（usagescope など）で書く: {bad}"
        ))
        .into());
    }
    aliases.sort();
    aliases.dedup();
    let (row, _created) = db
        .put_repo(&NewRepo {
            name: &name,
            deploy_from: &input.deploy_from,
            image: input.image.as_deref(),
            image_aliases: &aliases,
            recording_since,
        })
        .await
        .map_err(|e| Failure::write("PutRepo", e))?;
    Ok(PutRepoOutput {
        repo: repo(&row).map_err(|e| Failure::data("PutRepo", &e))?,
    })
}

pub async fn list_repos(
    db: Arc<Db>,
    _input: ListReposInput,
) -> Result<ListReposOutput, ListReposError> {
    let rows = db.repos().await.map_err(|e| Failure::db("ListRepos", e))?;
    let repos = rows
        .iter()
        .map(repo)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| Failure::data("ListRepos", &e))?;
    Ok(ListReposOutput { repos })
}

/// DB の行を答えの形にする。
pub fn repo(row: &RepoRow) -> Result<Repo, String> {
    let aliases: Vec<String> = serde_json::from_str(&row.image_aliases)
        .map_err(|e| format!("repo {} の image_aliases を読めない: {e}", row.name))?;
    Ok(Repo {
        name: row.name.clone(),
        deploy_from: row.deploy_from.clone(),
        image: row.image.clone(),
        image_aliases: (!aliases.is_empty()).then_some(aliases),
        recording_since: crate::datetime_opt(row.recording_since.as_deref())?,
        updated_at: crate::datetime(&row.received_at)?,
    })
}

/// image の名（tag と digest を除いた物）から repo を引く: repo の image と同じ名か、名の最後の部分が前の名の 1 つ。
pub fn by_image<'a>(
    repos: &'a [RepoRow],
    image: &four_keys_core::image::ImageRef,
) -> Option<&'a RepoRow> {
    repos
        .iter()
        .find(|r| r.image.as_deref() == Some(image.name.as_str()))
        .or_else(|| {
            repos.iter().find(|r| {
                serde_json::from_str::<Vec<String>>(&r.image_aliases)
                    .is_ok_and(|aliases| aliases.iter().any(|a| a == image.last()))
            })
        })
}
