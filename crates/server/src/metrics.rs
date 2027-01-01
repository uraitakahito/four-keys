//! GetMetrics・ListChanges・ListGaps: 4 つの数（core の metrics）・変更ごとのリードタイム・記し忘れの候補（core の infer）。
//! 表から 1 つの repo の行を読み（取り消した物は DB が除く）、障害は core の incident で壊したデプロイと終わりに結び、
//! core の infer で推し量りを足してから、core の metrics に渡す。
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use four_keys_core::incident::{DeploymentAt, IncidentAt, caused_by, ended_at};
use four_keys_core::infer::{self, GapKind, RecordedIncident, ReleaseIn};
use four_keys_core::metrics::{
    self, ChangeIn, Deploy, IncidentIn, Lead, Level, Levels as CoreLevels, Numbers as CoreNumbers,
    RepoIn,
};
use four_keys_core::version::Version;
use four_keys_sdk::error::{DismissGapError, GetMetricsError, ListChangesError, ListGapsError};
use four_keys_sdk::input::{DismissGapInput, GetMetricsInput, ListChangesInput, ListGapsInput};
use four_keys_sdk::model::{ChangeLead, Gap, Levels, Numbers, RepoNumbers, WeekNumbers};
use four_keys_sdk::output::{
    DismissGapOutput, GetMetricsOutput, ListChangesOutput, ListGapsOutput,
};
use time::OffsetDateTime;

use crate::db::{ChangeRow, Db, DeploymentRow, IncidentRow, RepoRow};
use crate::errors::Failure;

/// 窓を書かない時の長さ（週）。
const DEFAULT_WEEKS: i64 = 12;
/// 窓の長さの上限（週。10 年）。打ち違いで大きな答えを作らないため。
const MAX_WEEKS: i64 = 520;

/// 1 つの repo の、数の元の行。
struct Rows {
    repo: RepoRow,
    deployments: Vec<DeploymentRow>,
    changes: Vec<ChangeRow>,
    commits: Vec<(String, String)>,
    incidents: Vec<IncidentRow>,
    releases: Vec<(String, String)>,
    /// release から推し量るデプロイの id（`inferred:<tag>`。releases と同じ並び）。
    inferred_ids: Vec<String>,
    /// 記録のあるデプロイのバージョン（取り消した物も含む）。
    recorded_versions: Vec<String>,
    /// 記し始めた時（repo の recordingSince。無ければ repo を初めて足した時）。
    recording_since: Option<String>,
}

async fn rows(db: &Db, operation: &str, repo: RepoRow) -> Result<Rows, Failure> {
    let e = |e| Failure::db(operation, e);
    let releases = db.releases_of(&repo.name).await.map_err(e)?;
    Ok(Rows {
        deployments: db.deployments_of(&repo.name).await.map_err(e)?,
        changes: db.changes_of(&repo.name).await.map_err(e)?,
        commits: db.commits_of(&repo.name).await.map_err(e)?,
        incidents: db.incidents(Some(&repo.name), false).await.map_err(e)?,
        inferred_ids: releases
            .iter()
            .map(|(tag, _)| format!("inferred:{tag}"))
            .collect(),
        releases,
        recorded_versions: db.recorded_versions_of(&repo.name).await.map_err(e)?,
        recording_since: match &repo.recording_since {
            Some(since) => Some(since.clone()),
            None => db.repo_added_at(&repo.name).await.map_err(e)?,
        },
        repo,
    })
}

/// 行を core の形にする（障害は、壊したデプロイと終わりに結んでから）。
fn input(rows: &Rows) -> RepoIn<'_> {
    let at: Vec<DeploymentAt<'_>> = rows
        .deployments
        .iter()
        .map(|d| DeploymentAt {
            id: &d.id,
            version: d.version.as_deref(),
            started_at: &d.started_at,
        })
        .collect();
    let mut commits: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (id, sha) in &rows.commits {
        commits.entry(id.as_str()).or_default().insert(sha.as_str());
    }
    RepoIn {
        deploy_from: &rows.repo.deploy_from,
        deployments: rows
            .deployments
            .iter()
            .map(|d| Deploy {
                id: &d.id,
                version: d.version.as_deref(),
                digest: d.digest.as_deref(),
                sha: d.sha.as_deref(),
                started_at: &d.started_at,
                inferred: false,
            })
            .collect(),
        commits,
        changes: rows
            .changes
            .iter()
            .map(|c| ChangeIn {
                number: c.number,
                is_bot: c.is_bot,
                first_commit_at: c.first_commit_at.as_deref(),
                created_at: &c.created_at,
                first_review_at: c.first_review_at.as_deref(),
                merged_at: &c.merged_at,
                merge_sha: &c.merge_sha,
            })
            .collect(),
        incidents: rows
            .incidents
            .iter()
            .map(|i| {
                let it = IncidentAt {
                    started_at: &i.started_at,
                    version: i.version.as_deref(),
                    closed_at: i.closed_at.as_deref(),
                    fixed_version: i.fixed_version.as_deref(),
                };
                IncidentIn {
                    started_at: &i.started_at,
                    ended_at: ended_at(&it, &at),
                    caused_by: caused_by(&it, &at),
                    inferred: false,
                }
            })
            .collect(),
    }
}

/// 推し量りを足した数の元。
fn prepared<'a>(rows: &'a Rows, repo_in: &RepoIn<'a>, options: infer::Options) -> RepoIn<'a> {
    let versions: Vec<&str> = rows.recorded_versions.iter().map(String::as_str).collect();
    infer::prepare(
        repo_in,
        &release_ins(rows),
        &versions,
        rows.recording_since.as_deref(),
        options,
    )
}

/// release を core の形にする（推し量りのデプロイの id を添える）。
fn release_ins(rows: &Rows) -> Vec<ReleaseIn<'_>> {
    rows.releases
        .iter()
        .zip(&rows.inferred_ids)
        .map(|((tag, at), id)| ReleaseIn {
            tag,
            published_at: at,
            inferred_id: id,
        })
        .collect()
}

/// 窓（書かなければ、今の週の終わりまでの 12 週）を、DB の字にする。
fn window(
    from: Option<&aws_smithy_types::DateTime>,
    to: Option<&aws_smithy_types::DateTime>,
) -> Result<(String, String), Failure> {
    let to = match to {
        Some(t) => crate::stored_time("to", t).map_err(Failure::Invalid)?,
        None => {
            let today = OffsetDateTime::now_utc().date();
            let next_monday = today
                + time::Duration::days(7 - i64::from(today.weekday().number_days_from_monday()));
            crate::db::stamp(next_monday.midnight().assume_utc())
        }
    };
    let from = match from {
        Some(t) => crate::stored_time("from", t).map_err(Failure::Invalid)?,
        None => {
            let end = OffsetDateTime::parse(&to, &time::format_description::well_known::Rfc3339)
                .map_err(|e| Failure::Invalid(e.to_string()))?;
            crate::db::stamp(end - time::Duration::weeks(DEFAULT_WEEKS))
        }
    };
    check_window(&from, &to)?;
    Ok((from, to))
}

/// 窓が前から後ろへ向き、上限の内か。
fn check_window(from: &str, to: &str) -> Result<(), Failure> {
    if from >= to {
        return Err(Failure::Invalid(format!(
            "from（{from}）が to（{to}）より前でない"
        )));
    }
    if four_keys_core::metrics::hours(from, to).is_some_and(|h| h > (MAX_WEEKS * 7 * 24) as f64) {
        return Err(Failure::Invalid(format!(
            "窓が長すぎる（{MAX_WEEKS} 週まで）"
        )));
    }
    Ok(())
}

/// 元の始まり: 記し始めた時・最初のデプロイ（推し量りのデプロイも）・最初の merge の、いちばん早い物。
fn data_start<'a>(rows: &'a Rows, prepared: &RepoIn<'a>) -> Option<&'a str> {
    [
        rows.recording_since.as_deref(),
        prepared.deployments.iter().map(|d| d.started_at).min(),
        rows.changes.iter().map(|c| c.merged_at.as_str()).min(),
    ]
    .into_iter()
    .flatten()
    .min()
}

/// repo を名で絞る（無ければ 404）か、みな。
async fn repos(db: &Db, operation: &str, name: Option<&str>) -> Result<Vec<RepoRow>, Failure> {
    match name {
        Some(name) => match db.repo(name).await.map_err(|e| Failure::db(operation, e))? {
            Some(r) => Ok(vec![r]),
            None => Err(Failure::NotFound(format!("repo {name} は無い"))),
        },
        None => db.repos().await.map_err(|e| Failure::db(operation, e)),
    }
}

pub async fn get_metrics(
    db: Arc<Db>,
    input_: GetMetricsInput,
) -> Result<GetMetricsOutput, GetMetricsError> {
    let (from, to) = window(input_.from.as_ref(), input_.to.as_ref())?;
    let options = infer::Options {
        recorded_only: input_.recorded_only.unwrap_or(false),
        with_inferred: input_.with_inferred.unwrap_or(false),
    };
    if options.recorded_only && options.with_inferred {
        return Err(
            Failure::Invalid("recordedOnly と withInferred は一緒に書けない".to_owned()).into(),
        );
    }
    let mut out = Vec::new();
    for repo in repos(&db, "GetMetrics", input_.repo.as_deref()).await? {
        let rows = rows(&db, "GetMetrics", repo).await?;
        let base = input(&rows);
        let repo_in = prepared(&rows, &base, options);
        let (weeks, total) = metrics::weekly(&repo_in, &from, &to);
        let span = metrics::span_weeks(&from, &to, data_start(&rows, &repo_in), &crate::db::now());
        let levels = metrics::levels(&total, span);
        out.push(RepoNumbers {
            repo: rows.repo.name.clone(),
            deploy_from: rows.repo.deploy_from.clone(),
            weeks: weeks
                .into_iter()
                .map(|w| WeekNumbers {
                    week: w.week,
                    monday: w.monday,
                    numbers: numbers(&w.numbers),
                })
                .collect(),
            total: numbers(&total),
            levels: levels_of(&levels),
        });
    }
    Ok(GetMetricsOutput {
        from: crate::datetime(&from).map_err(|e| Failure::data("GetMetrics", &e))?,
        to: crate::datetime(&to).map_err(|e| Failure::data("GetMetrics", &e))?,
        repos: out,
    })
}

pub async fn list_changes(
    db: Arc<Db>,
    input_: ListChangesInput,
) -> Result<ListChangesOutput, ListChangesError> {
    let from = input_
        .from
        .as_ref()
        .map(|t| crate::stored_time("from", t))
        .transpose()
        .map_err(Failure::Invalid)?;
    let to = input_
        .to
        .as_ref()
        .map(|t| crate::stored_time("to", t))
        .transpose()
        .map_err(Failure::Invalid)?;
    if let (Some(f), Some(t)) = (&from, &to) {
        check_window(f, t)?;
    }
    let mut out = Vec::new();
    for repo in repos(&db, "ListChanges", input_.repo.as_deref()).await? {
        let rows = rows(&db, "ListChanges", repo).await?;
        let repo_in = input(&rows);
        let leads: HashMap<i64, Lead<'_>> = metrics::leads(&repo_in)
            .into_iter()
            .map(|l| (l.number, l))
            .collect();
        for c in &rows.changes {
            if from.as_deref().is_some_and(|f| c.merged_at.as_str() < f)
                || to.as_deref().is_some_and(|t| c.merged_at.as_str() >= t)
            {
                continue;
            }
            out.push(
                change(c, leads.get(&c.number)).map_err(|e| Failure::data("ListChanges", &e))?,
            );
        }
    }
    out.sort_by(|a, b| {
        (a.merged_at.as_nanos(), &a.repo, a.number).cmp(&(
            b.merged_at.as_nanos(),
            &b.repo,
            b.number,
        ))
    });
    Ok(ListChangesOutput { changes: out })
}

pub async fn list_gaps(
    db: Arc<Db>,
    input_: ListGapsInput,
) -> Result<ListGapsOutput, ListGapsError> {
    let now = crate::db::now();
    let mut out = Vec::new();
    for repo in repos(&db, "ListGaps", input_.repo.as_deref()).await? {
        let dismissed: Vec<Version> = db
            .dismissed_versions_of(&repo.name)
            .await
            .map_err(|e| Failure::db("ListGaps", e))?
            .iter()
            .filter_map(|v| Version::parse(v))
            .collect();
        let rows = rows(&db, "ListGaps", repo).await?;
        let base = input(&rows);
        let releases = release_ins(&rows);
        let recorded: Vec<RecordedIncident<'_>> = rows
            .incidents
            .iter()
            .zip(&base.incidents)
            .map(|(row, linked)| RecordedIncident {
                number: row.number,
                started_at: &row.started_at,
                closed: row.closed_at.is_some(),
                caused_by: linked.caused_by,
                fixed_version: row.fixed_version.as_deref(),
            })
            .collect();
        for g in infer::gaps(
            &base.deployments,
            &recorded,
            &releases,
            rows.recording_since.as_deref(),
            &now,
        ) {
            // 障害でないと記した直しのバージョンは、候補から外す（DismissGap）。
            if g.kind == GapKind::FixWithoutIncident
                && g.what
                    .and_then(Version::parse)
                    .is_some_and(|v| dismissed.contains(&v))
            {
                continue;
            }
            out.push(Gap {
                repo: rows.repo.name.clone(),
                kind: g.kind.as_str().to_owned(),
                at: crate::datetime(g.at).map_err(|e| Failure::data("ListGaps", &e))?,
                deployment_id: g.deployment_id.map(str::to_owned),
                what: g.what.map(str::to_owned),
                incident: g.incident,
                previous_version: g.previous_version.map(str::to_owned),
            });
        }
    }
    Ok(ListGapsOutput { gaps: out })
}

pub async fn dismiss_gap(
    db: Arc<Db>,
    input: DismissGapInput,
) -> Result<DismissGapOutput, DismissGapError> {
    let repo = format!("{}/{}", input.owner, input.name);
    if db
        .repo(&repo)
        .await
        .map_err(|e| Failure::db("DismissGap", e))?
        .is_none()
    {
        return Err(
            Failure::NotFound(format!("repo {repo} は無い（four-keys repo add で足す）")).into(),
        );
    }
    // バージョンは、ほかの書く操作と同じく core で読み、頭に v を付けて比べる（読めないバージョンは断る）。
    let version = crate::normalized(Some(&input.version))
        .map_err(Failure::Invalid)?
        .unwrap_or(input.version);
    db.put_dismissed_version(&repo, &version, &input.reason)
        .await
        .map_err(|e| Failure::write("DismissGap", e))?;
    Ok(DismissGapOutput {})
}

fn change(c: &ChangeRow, lead: Option<&Lead<'_>>) -> Result<ChangeLead, String> {
    Ok(ChangeLead {
        repo: c.repo.clone(),
        number: c.number,
        title: c.title.clone(),
        author: c.author.clone(),
        is_bot: c.is_bot,
        issue_key: c.issue_key.clone(),
        first_commit_at: crate::datetime_opt(c.first_commit_at.as_deref())?,
        created_at: crate::datetime(&c.created_at)?,
        merged_at: crate::datetime(&c.merged_at)?,
        merge_sha: c.merge_sha.clone(),
        deployment_id: lead.map(|l| l.deployment_id.to_owned()),
        deployed_at: lead.map(|l| crate::datetime(l.deployed_at)).transpose()?,
        lead_time_hours: lead.map(|l| l.total),
        coding_hours: lead.and_then(|l| l.coding),
        pickup_hours: lead.and_then(|l| l.pickup),
        review_hours: lead.map(|l| l.review),
        deploy_hours: lead.map(|l| l.deploy),
    })
}

fn numbers(n: &CoreNumbers) -> Numbers {
    let int = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
    Numbers {
        deployments: int(n.deployments),
        failed_deployments: int(n.failed_deployments),
        inferred_failed_deployments: int(n.inferred_failed_deployments),
        changes: int(n.changes),
        lead_time_median_hours: n.lead_time_median_hours,
        coding_median_hours: n.coding_median_hours,
        pickup_median_hours: n.pickup_median_hours,
        review_median_hours: n.review_median_hours,
        deploy_median_hours: n.deploy_median_hours,
        change_failure_rate: n.change_failure_rate,
        recoveries: int(n.recoveries),
        recovery_median_hours: n.recovery_median_hours,
    }
}

fn levels_of(l: &CoreLevels) -> Levels {
    let name = |v: Option<Level>| v.map(|v| v.as_str().to_owned());
    Levels {
        deployment_frequency: name(l.deployment_frequency),
        lead_time: name(l.lead_time),
        change_failure_rate: name(l.change_failure_rate),
        recovery_time: name(l.recovery_time),
    }
}
