//! PutDeployment・ListDeployments: デプロイ（動き始めた回）。
use std::sync::Arc;

use four_keys_core::image::ImageRef;
use four_keys_core::version::Version;
use four_keys_sdk::error::{ListDeploymentsError, PutDeploymentError, VoidDeploymentError};
use four_keys_sdk::input::{ListDeploymentsInput, PutDeploymentInput, VoidDeploymentInput};
use four_keys_sdk::model::Deployment;
use four_keys_sdk::output::{ListDeploymentsOutput, PutDeploymentOutput, VoidDeploymentOutput};

use crate::db::{Db, DeploymentFilter, DeploymentRow, NewDeployment};
use crate::errors::Failure;

/// 1 ページの既定の数。
const PAGE: i32 = 100;

pub async fn put_deployment(
    db: Arc<Db>,
    input: PutDeploymentInput,
) -> Result<PutDeploymentOutput, PutDeploymentError> {
    let started_at =
        crate::stored_time("startedAt", &input.started_at).map_err(Failure::Invalid)?;
    let image = match input.image_ref.as_deref() {
        Some(s) => Some(ImageRef::parse(s).ok_or_else(|| {
            Failure::Invalid(format!(
                "imageRef を読めない（<名>:<tag>・<名>@sha256:…・<名>:<tag>@sha256:… のどれか）: {s}"
            ))
        })?),
        None => None,
    };
    // バージョン: 送られた物、無ければ image の tag（バージョンとして読める時だけ）。
    let version = crate::normalized(
        input
            .version
            .clone()
            .or_else(|| {
                image
                    .as_ref()
                    .and_then(|i| i.tag.clone())
                    .filter(|t| Version::parse(t).is_some())
            })
            .as_deref(),
    )
    .map_err(Failure::Invalid)?;
    let digest = input
        .digest
        .clone()
        .or_else(|| image.as_ref().and_then(|i| i.digest.clone()));
    if let (Some(sent), Some(from_image)) = (
        &input.digest,
        image.as_ref().and_then(|i| i.digest.as_ref()),
    ) && sent != from_image
    {
        return Err(Failure::Invalid("digest と imageRef の digest が違う".to_owned()).into());
    }
    // 送られたバージョンと image の tag（バージョンとして読める時）が違えば断る（表は足すだけで、後から直せないため）。
    if let (Some(sent), Some(tag)) = (
        input.version.as_deref(),
        image
            .as_ref()
            .and_then(|i| i.tag.as_deref())
            .filter(|t| Version::parse(t).is_some()),
    ) && !four_keys_core::incident::same_version(sent, tag)
    {
        return Err(Failure::Invalid(format!(
            "version（{sent}）と imageRef の tag（{tag}）が違う"
        ))
        .into());
    }
    if version.is_none() && digest.is_none() && input.sha.is_none() {
        return Err(Failure::Invalid(
            "バージョン・digest・sha のどれかが要る（version・digest・sha か、バージョンの tag か digest の付いた imageRef）".to_owned(),
        )
        .into());
    }
    let repo = match (&input.repo, &image) {
        (Some(name), image) => {
            let named = db
                .repo(name)
                .await
                .map_err(|e| Failure::db("PutDeployment", e))?
                .ok_or_else(|| {
                    Failure::NotFound(format!("repo {name} は無い（four-keys repo add で足す）"))
                })?;
            // image も送られたら、その repo の image か前の名かを見る（違う repo の行を残さないため）。
            if let Some(image) = image
                && crate::repos::by_image(std::slice::from_ref(&named), image).is_none()
            {
                return Err(Failure::Invalid(format!(
                    "imageRef の image（{}）は repo {name} の image でも前の名でもない",
                    image.name
                ))
                .into());
            }
            named.name
        }
        (None, Some(image)) => {
            let repos = db
                .repos()
                .await
                .map_err(|e| Failure::db("PutDeployment", e))?;
            crate::repos::by_image(&repos, image)
                .ok_or_else(|| {
                    Failure::NotFound(format!(
                        "image {} の repo は無い（repo の image か前の名に足す）",
                        image.name
                    ))
                })?
                .name
                .clone()
        }
        (None, None) => {
            return Err(Failure::Invalid("repo か imageRef のどちらかが要る".to_owned()).into());
        }
    };
    let (row, created) = db
        .put_deployment(&NewDeployment {
            id: &input.id,
            repo: &repo,
            version: version.as_deref(),
            image_ref: input.image_ref.as_deref(),
            digest: digest.as_deref(),
            sha: input.sha.as_deref(),
            started_at: &started_at,
            source: &input.source,
            // 同じ id の 2 度目は、送られた物で比べる（image から引いた repo は、間に repo の image を替えると替わるため）。
            sent_repo: input.repo.is_some(),
        })
        .await
        .map_err(|e| Failure::write("PutDeployment", e))?;
    Ok(PutDeploymentOutput {
        deployment: deployment(&row).map_err(|e| Failure::data("PutDeployment", &e))?,
        created,
    })
}

pub async fn list_deployments(
    db: Arc<Db>,
    input: ListDeploymentsInput,
) -> Result<ListDeploymentsOutput, ListDeploymentsError> {
    if let Some(name) = &input.repo
        && db
            .repo(name)
            .await
            .map_err(|e| Failure::db("ListDeployments", e))?
            .is_none()
    {
        return Err(Failure::NotFound(format!("repo {name} は無い")).into());
    }
    let from = input
        .from
        .as_ref()
        .map(|t| crate::stored_time("from", t))
        .transpose()
        .map_err(Failure::Invalid)?;
    let to = input
        .to
        .as_ref()
        .map(|t| crate::stored_time("to", t))
        .transpose()
        .map_err(Failure::Invalid)?;
    let after = match &input.next_token {
        Some(token) => Some(
            token
                .split_once('|')
                .map(|(at, id)| (at.to_owned(), id.to_owned()))
                .ok_or_else(|| {
                    Failure::Invalid(
                        "nextToken を読めない（前の答えの物をそのまま渡す）".to_owned(),
                    )
                })?,
        ),
        None => None,
    };
    let limit = input.max_results.unwrap_or(PAGE);
    let rows = db
        .deployments(&DeploymentFilter {
            repo: input.repo.as_deref(),
            from,
            to,
            after,
            limit: i64::from(limit) + 1,
        })
        .await
        .map_err(|e| Failure::db("ListDeployments", e))?;
    let more = rows.len() > usize::try_from(limit).unwrap_or(usize::MAX);
    let rows = &rows[..rows.len().min(usize::try_from(limit).unwrap_or(usize::MAX))];
    let next_token = more
        .then(|| rows.last().map(|r| format!("{}|{}", r.started_at, r.id)))
        .flatten();
    let deployments = rows
        .iter()
        .map(deployment)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| Failure::data("ListDeployments", &e))?;
    Ok(ListDeploymentsOutput {
        deployments,
        next_token,
    })
}

pub async fn void_deployment(
    db: Arc<Db>,
    input: VoidDeploymentInput,
) -> Result<VoidDeploymentOutput, VoidDeploymentError> {
    db.put_void("deployment", &input.id, &input.reason)
        .await
        .map_err(|e| Failure::write("VoidDeployment", e))?;
    Ok(VoidDeploymentOutput {})
}

/// DB の行を答えの形にする。
pub fn deployment(row: &DeploymentRow) -> Result<Deployment, String> {
    Ok(Deployment {
        id: row.id.clone(),
        repo: row.repo.clone(),
        version: row.version.clone(),
        image_ref: row.image_ref.clone(),
        digest: row.digest.clone(),
        sha: row.sha.clone(),
        started_at: crate::datetime(&row.started_at)?,
        source: row.source.clone(),
        received_at: crate::datetime(&row.received_at)?,
    })
}
