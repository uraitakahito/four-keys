//! OpenIncident・CloseIncident・ListIncidents: 障害。壊したデプロイと終わりは、読む時に結ぶ（[`four_keys_core::incident`]）。
use std::collections::HashMap;
use std::sync::Arc;

use four_keys_core::incident::{DeploymentAt, IncidentAt, caused_by, ended_at};
use four_keys_sdk::error::{
    CloseIncidentError, ListIncidentsError, OpenIncidentError, VoidIncidentError,
};
use four_keys_sdk::input::{
    CloseIncidentInput, ListIncidentsInput, OpenIncidentInput, VoidIncidentInput,
};
use four_keys_sdk::model::Incident;
use four_keys_sdk::output::{
    CloseIncidentOutput, ListIncidentsOutput, OpenIncidentOutput, VoidIncidentOutput,
};

use crate::db::{Db, DeploymentRow, IncidentRow};
use crate::errors::Failure;

pub async fn open_incident(
    db: Arc<Db>,
    input: OpenIncidentInput,
) -> Result<OpenIncidentOutput, OpenIncidentError> {
    if db
        .repo(&input.repo)
        .await
        .map_err(|e| Failure::db("OpenIncident", e))?
        .is_none()
    {
        return Err(Failure::NotFound(format!(
            "repo {} は無い（four-keys repo add で足す）",
            input.repo
        ))
        .into());
    }
    let at = match &input.started_at {
        Some(t) => crate::stored_time("startedAt", t).map_err(Failure::Invalid)?,
        None => crate::db::now(),
    };
    let version = crate::normalized(input.version.as_deref()).map_err(Failure::Invalid)?;
    let number = db
        .open_incident(
            &input.repo,
            &input.title,
            &at,
            version.as_deref(),
            input.client_token.as_deref(),
        )
        .await
        .map_err(|e| Failure::write("OpenIncident", e))?;
    Ok(OpenIncidentOutput {
        incident: one(&db, "OpenIncident", number).await?,
    })
}

pub async fn close_incident(
    db: Arc<Db>,
    input: CloseIncidentInput,
) -> Result<CloseIncidentOutput, CloseIncidentError> {
    let at = match &input.closed_at {
        Some(t) => crate::stored_time("closedAt", t).map_err(Failure::Invalid)?,
        None => crate::db::now(),
    };
    // 無い・もう閉じた、を先に返す（閉じた時の確かめより前。db.close_incident も同じ物を見て断る）。
    let open = db
        .incident(input.number)
        .await
        .map_err(|e| Failure::db("CloseIncident", e))?
        .ok_or_else(|| Failure::NotFound(format!("障害 {} は無い", input.number)))?;
    let version = crate::normalized(input.version.as_deref()).map_err(Failure::Invalid)?;
    if let Some(closed_at) = &open.closed_at {
        // 同じ中身の 2 度目（時間切れの後の打ち直し）は、閉じた障害を返す。閉じた時を名指さなかった打ち直しは、バージョンだけを比べる。
        let same_time = input.closed_at.is_none() || closed_at == &at;
        if same_time && open.fixed_version == version {
            return Ok(CloseIncidentOutput {
                incident: one(&db, "CloseIncident", input.number).await?,
            });
        }
        return Err(Failure::Conflict(format!(
            "障害 {} はもう閉じている（閉じた時 {closed_at}・直したバージョン {}）",
            input.number,
            open.fixed_version.as_deref().unwrap_or("-")
        ))
        .into());
    }
    if at < open.started_at {
        return Err(Failure::Invalid(format!(
            "閉じた時（{at}）が始まり（{}）より前",
            open.started_at
        ))
        .into());
    }
    db.close_incident(input.number, &at, version.as_deref())
        .await
        .map_err(|e| Failure::write("CloseIncident", e))?;
    Ok(CloseIncidentOutput {
        incident: one(&db, "CloseIncident", input.number).await?,
    })
}

pub async fn list_incidents(
    db: Arc<Db>,
    input: ListIncidentsInput,
) -> Result<ListIncidentsOutput, ListIncidentsError> {
    let open_only = match input.open {
        None => false,
        Some(true) => true,
        Some(false) => {
            return Err(Failure::Invalid(
                "open は true だけを受ける（みなを読むなら付けない）".to_owned(),
            )
            .into());
        }
    };
    if let Some(name) = &input.repo
        && db
            .repo(name)
            .await
            .map_err(|e| Failure::db("ListIncidents", e))?
            .is_none()
    {
        return Err(Failure::NotFound(format!("repo {name} は無い")).into());
    }
    let rows = db
        .incidents(input.repo.as_deref(), open_only)
        .await
        .map_err(|e| Failure::db("ListIncidents", e))?;
    let mut deployments: HashMap<String, Vec<DeploymentRow>> = HashMap::new();
    let mut incidents = Vec::with_capacity(rows.len());
    for row in &rows {
        if !deployments.contains_key(&row.repo) {
            let ds = db
                .deployments_of(&row.repo)
                .await
                .map_err(|e| Failure::db("ListIncidents", e))?;
            deployments.insert(row.repo.clone(), ds);
        }
        incidents.push(
            incident(row, &deployments[&row.repo])
                .map_err(|e| Failure::data("ListIncidents", &e))?,
        );
    }
    Ok(ListIncidentsOutput { incidents })
}

pub async fn void_incident(
    db: Arc<Db>,
    input: VoidIncidentInput,
) -> Result<VoidIncidentOutput, VoidIncidentError> {
    db.put_void("incident", &input.number.to_string(), &input.reason)
        .await
        .map_err(|e| Failure::write("VoidIncident", e))?;
    Ok(VoidIncidentOutput {})
}

/// 書いた後の 1 つの障害を、結んだ形で読む。
async fn one(db: &Db, operation: &str, number: i64) -> Result<Incident, Failure> {
    let row = db
        .incident(number)
        .await
        .map_err(|e| Failure::db(operation, e))?
        .ok_or_else(|| Failure::data(operation, &format!("書いた障害 {number} を読めない")))?;
    let ds = db
        .deployments_of(&row.repo)
        .await
        .map_err(|e| Failure::db(operation, e))?;
    incident(&row, &ds).map_err(|e| Failure::data(operation, &e))
}

/// 障害を、壊したデプロイと終わりに結んで答えの形にする。
fn incident(row: &IncidentRow, deployments: &[DeploymentRow]) -> Result<Incident, String> {
    let at: Vec<DeploymentAt<'_>> = deployments
        .iter()
        .map(|d| DeploymentAt {
            id: &d.id,
            version: d.version.as_deref(),
            started_at: &d.started_at,
        })
        .collect();
    let i = IncidentAt {
        started_at: &row.started_at,
        version: row.version.as_deref(),
        closed_at: row.closed_at.as_deref(),
        fixed_version: row.fixed_version.as_deref(),
    };
    let caused = caused_by(&i, &at)
        .and_then(|id| deployments.iter().find(|d| d.id == id))
        .map(crate::deployments::deployment)
        .transpose()?;
    Ok(Incident {
        number: row.number,
        repo: row.repo.clone(),
        title: row.title.clone(),
        started_at: crate::datetime(&row.started_at)?,
        version: row.version.clone(),
        caused_by: caused,
        closed_at: crate::datetime_opt(row.closed_at.as_deref())?,
        fixed_version: row.fixed_version.clone(),
        ended_at: crate::datetime_opt(ended_at(&i, &at))?,
    })
}
