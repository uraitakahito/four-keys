//! 4 つの数。DB も網も持たず、1 つの repo の行から、週ごと（ISO の週・UTC）と窓の全体の数を出す。
//!
//! - デプロイ: deploy_from が container の repo は、前に動いていたバージョン（か digest・sha）と違う物が動き始めた時だけ数える
//!   （同じバージョンの起こし直しは、設定を替えただけのことが多い）。merge・release の repo は、全て数える。
//! - リードタイム: 変更（bot を除く）の最初の commit から、その merge の commit を含む最初の数えたデプロイが動き始めるまで。
//!   含むかは、デプロイの間の commit（取り込みが git の履歴から出す）か、デプロイの sha そのもので見る。
//!   4 区間（DevLake）: 書く（最初の commit → PR）・拾う（PR → 最初の review）・見る（→ merge）・出す（merge → デプロイ）。
//!   review が無ければ、拾うは無く、見るは PR を開いた時から。
//! - 変更障害率: 障害が結ばれた数えたデプロイ ÷ 数えたデプロイ。障害が数えないデプロイ（同じバージョンの起こし直し）に結ばれて
//!   いれば、その前の数えたデプロイに結ぶ。
//! - 復元時間: 障害の始まりから終わりまで（終わりは core の incident が決める）。閉じた物だけ。
//! - 段（DORA 2023。DevLake の閾値）: 頻度は週の平均、ほかは中央値。
//!
//! 時刻は four-keys の字（UTC・RFC 3339）。読めない時刻の行は数に入れない。
use std::collections::{HashMap, HashSet};

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::version::Version;

/// 数えるデプロイの元の 1 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deploy<'a> {
    pub id: &'a str,
    pub version: Option<&'a str>,
    pub digest: Option<&'a str>,
    pub sha: Option<&'a str>,
    pub started_at: &'a str,
    /// 推し量りのデプロイ（core の infer が足した、起こし直しの記録が無い release）。
    pub inferred: bool,
}

/// merge した変更。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeIn<'a> {
    pub number: i64,
    pub is_bot: bool,
    pub first_commit_at: Option<&'a str>,
    pub created_at: &'a str,
    pub first_review_at: Option<&'a str>,
    pub merged_at: &'a str,
    pub merge_sha: &'a str,
}

/// 結んだ障害。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncidentIn<'a> {
    pub started_at: &'a str,
    pub ended_at: Option<&'a str>,
    /// 壊したデプロイの id（core の incident が見立てた物）。
    pub caused_by: Option<&'a str>,
    /// 推し量りの障害（core の infer が足した、記し始める前の直しのバージョン）。
    pub inferred: bool,
}

/// 1 つの repo の数の元。
#[derive(Debug, Clone, Default)]
pub struct RepoIn<'a> {
    pub deploy_from: &'a str,
    pub deployments: Vec<Deploy<'a>>,
    /// デプロイの id → そのデプロイに入った commit。
    pub commits: HashMap<&'a str, HashSet<&'a str>>,
    pub changes: Vec<ChangeIn<'a>>,
    pub incidents: Vec<IncidentIn<'a>>,
}

/// 変更 1 つのリードタイム（時間）。
#[derive(Debug, Clone, PartialEq)]
pub struct Lead<'a> {
    pub number: i64,
    pub deployment_id: &'a str,
    pub deployed_at: &'a str,
    pub total: f64,
    pub coding: Option<f64>,
    pub pickup: Option<f64>,
    pub review: f64,
    pub deploy: f64,
}

/// 数（週 1 つ、か窓の全体）。中央値は、元が無ければ空。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Numbers {
    pub deployments: u32,
    pub failed_deployments: u32,
    /// failed_deployments のうち、推し量りの障害だけが結ばれた物。
    pub inferred_failed_deployments: u32,
    pub changes: u32,
    pub lead_time_median_hours: Option<f64>,
    pub coding_median_hours: Option<f64>,
    pub pickup_median_hours: Option<f64>,
    pub review_median_hours: Option<f64>,
    pub deploy_median_hours: Option<f64>,
    pub change_failure_rate: Option<f64>,
    pub recoveries: u32,
    pub recovery_median_hours: Option<f64>,
}

/// 週の数。
#[derive(Debug, Clone, PartialEq)]
pub struct Week {
    /// `2026-W49`（ISO の週）。
    pub week: String,
    /// 週の初めの月曜（UTC）の `2026-11-30`。
    pub monday: String,
    pub numbers: Numbers,
}

/// DORA 2023 の段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Elite,
    High,
    Medium,
    Low,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Elite => "elite",
            Level::High => "high",
            Level::Medium => "medium",
            Level::Low => "low",
        }
    }
}

/// 4 つの数の段（元が無い数は空）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Levels {
    pub deployment_frequency: Option<Level>,
    pub lead_time: Option<Level>,
    pub change_failure_rate: Option<Level>,
    pub recovery_time: Option<Level>,
}

/// 数えるデプロイ（動き始めた順）。container の repo は、前と違うバージョン（か digest・sha）だけ。
pub fn counted<'a>(deploy_from: &str, deployments: &[Deploy<'a>]) -> Vec<Deploy<'a>> {
    let mut sorted: Vec<Deploy<'a>> = deployments.to_vec();
    sorted.sort_by(|a, b| (a.started_at, a.id).cmp(&(b.started_at, b.id)));
    if deploy_from != "container" {
        return sorted;
    }
    let mut out: Vec<Deploy<'a>> = Vec::new();
    let mut previous: Option<String> = None;
    for d in sorted {
        let what = identity(&d);
        if what.is_some() && what == previous {
            continue;
        }
        previous = what;
        out.push(d);
    }
    out
}

/// 何が動いているか（バージョンは頭の v をそろえる。無ければ digest、無ければ sha）。
fn identity(d: &Deploy<'_>) -> Option<String> {
    d.version
        .map(|v| Version::parse(v).map_or_else(|| v.to_owned(), |p| p.to_string()))
        .or_else(|| d.digest.map(str::to_owned))
        .or_else(|| d.sha.map(str::to_owned))
}

/// 変更ごとのリードタイム（bot と、まだ数えたデプロイに入っていない変更は除く）。
pub fn leads<'a>(repo: &RepoIn<'a>) -> Vec<Lead<'a>> {
    let deployed = counted(repo.deploy_from, &repo.deployments);
    let mut out = Vec::new();
    for c in repo.changes.iter().filter(|c| !c.is_bot) {
        let Some(d) = deployed.iter().find(|d| {
            d.sha == Some(c.merge_sha)
                || repo
                    .commits
                    .get(d.id)
                    .is_some_and(|shas| shas.contains(c.merge_sha))
        }) else {
            continue;
        };
        let start = c.first_commit_at.unwrap_or(c.created_at);
        // merge より後の review は、merge の前の拾い・見るに入らないので、review 無しと扱う。
        let review_at = c.first_review_at.filter(|r| *r <= c.merged_at);
        let (Some(total), Some(review), Some(deploy)) = (
            hours(start, d.started_at),
            hours(review_at.unwrap_or(c.created_at), c.merged_at),
            hours(c.merged_at, d.started_at),
        ) else {
            continue;
        };
        out.push(Lead {
            number: c.number,
            deployment_id: d.id,
            deployed_at: d.started_at,
            total,
            coding: c.first_commit_at.and_then(|f| hours(f, c.created_at)),
            pickup: review_at.and_then(|r| hours(c.created_at, r)),
            review,
            deploy,
        });
    }
    out
}

/// 窓（`from` を含み `to` を含まない。字の時刻）の、週ごとの数と全体の数。週は数の元のある週だけでなく、窓の週をみな並べる。
pub fn weekly(repo: &RepoIn<'_>, from: &str, to: &str) -> (Vec<Week>, Numbers) {
    let deployed = counted(repo.deploy_from, &repo.deployments);
    let in_window = |t: &str| t >= from && t < to;
    let (failed, inferred_only) = failed_deployments(repo, &deployed);
    let leads = leads(repo);
    let recoveries: Vec<(&str, f64)> = repo
        .incidents
        .iter()
        .filter_map(|i| Some((i.started_at, hours(i.started_at, i.ended_at?)?)))
        .collect();

    let mut weeks: Vec<Week> = week_keys(from, to)
        .into_iter()
        .map(|(week, monday)| Week {
            week,
            monday,
            numbers: Numbers::default(),
        })
        .collect();
    let mut index: HashMap<String, usize> = HashMap::new();
    for (i, w) in weeks.iter().enumerate() {
        index.insert(w.week.clone(), i);
    }

    let mut all_deploys = Vec::new();
    let mut per_week_deploys: HashMap<usize, Vec<&Deploy<'_>>> = HashMap::new();
    for d in deployed.iter().filter(|d| in_window(d.started_at)) {
        all_deploys.push(d);
        if let Some(&i) = week_of(d.started_at).and_then(|w| index.get(&w)) {
            per_week_deploys.entry(i).or_default().push(d);
        }
    }
    let mut all_leads = Vec::new();
    let mut per_week_leads: HashMap<usize, Vec<&Lead<'_>>> = HashMap::new();
    for l in leads.iter().filter(|l| in_window(l.deployed_at)) {
        all_leads.push(l);
        if let Some(&i) = week_of(l.deployed_at).and_then(|w| index.get(&w)) {
            per_week_leads.entry(i).or_default().push(l);
        }
    }
    let mut all_rec = Vec::new();
    let mut per_week_rec: HashMap<usize, Vec<f64>> = HashMap::new();
    for (at, h) in recoveries.iter().filter(|(at, _)| in_window(at)) {
        all_rec.push(*h);
        if let Some(&i) = week_of(at).and_then(|w| index.get(&w)) {
            per_week_rec.entry(i).or_default().push(*h);
        }
    }
    for (i, w) in weeks.iter_mut().enumerate() {
        w.numbers = numbers(
            per_week_deploys.get(&i).map_or(&[][..], Vec::as_slice),
            (&failed, &inferred_only),
            per_week_leads.get(&i).map_or(&[][..], Vec::as_slice),
            per_week_rec.get(&i).map_or(&[][..], Vec::as_slice),
        );
    }
    let total = numbers(
        &all_deploys,
        (&failed, &inferred_only),
        &all_leads,
        &all_rec,
    );
    (weeks, total)
}

/// 障害が結ばれた、数えたデプロイの id（数えないデプロイに結ばれた障害は、その前の数えたデプロイへ）と、
/// そのうち推し量りの障害だけが結ばれた物。
fn failed_deployments<'a>(
    repo: &RepoIn<'a>,
    deployed: &[Deploy<'a>],
) -> (HashSet<&'a str>, HashSet<&'a str>) {
    let all: HashMap<&str, &Deploy<'a>> = repo.deployments.iter().map(|d| (d.id, d)).collect();
    let mut out = HashSet::new();
    let mut recorded = HashSet::new();
    for i in &repo.incidents {
        let Some(cause) = i.caused_by.and_then(|id| all.get(id)) else {
            continue;
        };
        if let Some(d) = deployed
            .iter()
            .rfind(|d| (d.started_at, d.id) <= (cause.started_at, cause.id))
        {
            out.insert(d.id);
            if !i.inferred {
                recorded.insert(d.id);
            }
        }
    }
    let inferred_only = out.difference(&recorded).copied().collect();
    (out, inferred_only)
}

fn numbers(
    deploys: &[&Deploy<'_>],
    (failed, inferred_only): (&HashSet<&str>, &HashSet<&str>),
    leads: &[&Lead<'_>],
    recoveries: &[f64],
) -> Numbers {
    let failed_here = deploys.iter().filter(|d| failed.contains(d.id)).count();
    let n = deploys.len();
    Numbers {
        deployments: count(n),
        failed_deployments: count(failed_here),
        inferred_failed_deployments: count(
            deploys
                .iter()
                .filter(|d| inferred_only.contains(d.id))
                .count(),
        ),
        changes: count(leads.len()),
        lead_time_median_hours: median(leads.iter().map(|l| l.total).collect()),
        coding_median_hours: median(leads.iter().filter_map(|l| l.coding).collect()),
        pickup_median_hours: median(leads.iter().filter_map(|l| l.pickup).collect()),
        review_median_hours: median(leads.iter().map(|l| l.review).collect()),
        deploy_median_hours: median(leads.iter().map(|l| l.deploy).collect()),
        change_failure_rate: (n > 0).then(|| ratio(failed_here, n)),
        recoveries: count(recoveries.len()),
        recovery_median_hours: median(recoveries.to_vec()),
    }
}

/// 窓の全体の数の段（DORA 2023。DevLake の閾値）。頻度は週の平均で、`span_weeks`（元のある長さ。[`span_weeks`]）で割る。
pub fn levels(total: &Numbers, span_weeks: Option<f64>) -> Levels {
    let per_week = span_weeks.map(|w| f64::from(total.deployments) / w);
    Levels {
        deployment_frequency: per_week.map(|w| {
            if w >= 5.0 {
                Level::Elite
            } else if w >= 1.0 {
                Level::High
            } else if w * 52.0 / 12.0 >= 1.0 {
                Level::Medium
            } else {
                Level::Low
            }
        }),
        lead_time: total.lead_time_median_hours.map(|h| {
            if h < 24.0 {
                Level::Elite
            } else if h < 24.0 * 7.0 {
                Level::High
            } else if h < 24.0 * 30.0 {
                Level::Medium
            } else {
                Level::Low
            }
        }),
        change_failure_rate: total.change_failure_rate.map(|r| {
            if r <= 0.05 {
                Level::Elite
            } else if r <= 0.10 {
                Level::High
            } else if r <= 0.15 {
                Level::Medium
            } else {
                Level::Low
            }
        }),
        recovery_time: total.recovery_median_hours.map(|h| {
            if h < 1.0 {
                Level::Elite
            } else if h < 24.0 {
                Level::High
            } else if h < 24.0 * 7.0 {
                Level::Medium
            } else {
                Level::Low
            }
        }),
    }
}

/// 頻度を割る長さ（週）: 窓のうち、元のある所（`data_start` から）で、今（`now`）までの長さ。1 週より短ければ 1 週
/// （始まったばかりの週で、平均が大きく出すぎないように）。元が窓の後ろにしか無い・窓が今より後なら空。
pub fn span_weeks(from: &str, to: &str, data_start: Option<&str>, now: &str) -> Option<f64> {
    let start = match data_start {
        Some(d) if d > from => d,
        Some(_) => from,
        None => return None,
    };
    let end = if now < to { now } else { to };
    let days = hours(start, end)? / 24.0;
    (days > 0.0).then(|| (days / 7.0).max(1.0))
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn ratio(a: usize, b: usize) -> f64 {
    f64::from(count(a)) / f64::from(count(b))
}

/// 中央値（偶数なら真ん中の 2 つの平均）。
pub fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        (values[mid - 1] + values[mid]) / 2.0
    } else {
        values[mid]
    })
}

fn parse(t: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(t, &Rfc3339).ok()
}

/// `from` から `to` までの時間（負なら 0 にせず、読めなければ空）。
pub fn hours(from: &str, to: &str) -> Option<f64> {
    let d = parse(to)? - parse(from)?;
    Some(d.as_seconds_f64() / 3600.0)
}

/// 時刻の ISO の週（`2026-W49`。UTC）。
pub fn week_of(t: &str) -> Option<String> {
    let t = parse(t)?.to_offset(time::UtcOffset::UTC);
    let (year, week, _) = t.date().to_iso_week_date();
    Some(format!("{year}-W{week:02}"))
}

/// 窓の週をみな（週と、その月曜の日付）。
fn week_keys(from: &str, to: &str) -> Vec<(String, String)> {
    let (Some(from), Some(to)) = (parse(from), parse(to)) else {
        return Vec::new();
    };
    let mut day = from.to_offset(time::UtcOffset::UTC).date();
    day = day - time::Duration::days(i64::from(day.weekday().number_days_from_monday()));
    let end = to.to_offset(time::UtcOffset::UTC);
    let mut out = Vec::new();
    while day.midnight().assume_utc() < end {
        let (year, week, _) = day.to_iso_week_date();
        out.push((format!("{year}-W{week:02}"), day.to_string()));
        day += time::Duration::days(7);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d<'a>(id: &'a str, version: &'a str, at: &'a str) -> Deploy<'a> {
        Deploy {
            id,
            version: Some(version),
            digest: None,
            sha: None,
            started_at: at,
            inferred: false,
        }
    }

    fn change<'a>(
        number: i64,
        first: &'a str,
        created: &'a str,
        merged: &'a str,
        sha: &'a str,
    ) -> ChangeIn<'a> {
        ChangeIn {
            number,
            is_bot: false,
            first_commit_at: Some(first),
            created_at: created,
            first_review_at: None,
            merged_at: merged,
            merge_sha: sha,
        }
    }

    #[test]
    fn container_の同じバージョンの起こし直しは数えない() {
        let ds = [
            d("a", "v1.0.0", "2026-12-01T00:00:00Z"),
            d("b", "1.0.0", "2026-12-01T01:00:00Z"),
            d("c", "v1.0.1", "2026-12-01T02:00:00Z"),
        ];
        let ids: Vec<&str> = counted("container", &ds).iter().map(|d| d.id).collect();
        assert_eq!(ids, ["a", "c"]);
        assert_eq!(
            counted("merge", &ds).len(),
            3,
            "merge と release はみな数える"
        );
    }

    #[test]
    fn リードタイムは含んだ最初のデプロイまで_bot_は除く() {
        let mut repo = RepoIn {
            deploy_from: "container",
            deployments: vec![
                d("d1", "v1.0.0", "2026-12-01T12:00:00Z"),
                d("d2", "v1.0.1", "2026-12-02T12:00:00Z"),
            ],
            ..RepoIn::default()
        };
        repo.commits.insert("d2", HashSet::from(["m1", "x"]));
        repo.changes = vec![
            change(
                1,
                "2026-12-01T00:00:00Z",
                "2026-12-01T06:00:00Z",
                "2026-12-02T00:00:00Z",
                "m1",
            ),
            change(
                2,
                "2026-12-02T00:00:00Z",
                "2026-12-02T01:00:00Z",
                "2026-12-02T02:00:00Z",
                "not-deployed",
            ),
            ChangeIn {
                is_bot: true,
                ..change(
                    3,
                    "2026-12-01T00:00:00Z",
                    "2026-12-01T00:00:00Z",
                    "2026-12-01T00:00:00Z",
                    "x",
                )
            },
        ];
        let leads = leads(&repo);
        assert_eq!(leads.len(), 1);
        let l = &leads[0];
        assert_eq!((l.number, l.deployment_id), (1, "d2"));
        assert_eq!(l.total, 36.0);
        assert_eq!(l.coding, Some(6.0));
        assert_eq!(l.pickup, None);
        assert_eq!(
            l.review, 18.0,
            "review が無ければ PR を開いた時から merge まで"
        );
        assert_eq!(l.deploy, 12.0);
    }

    #[test]
    fn merge_の_repo_はデプロイの_sha_で結ぶ() {
        let repo = RepoIn {
            deploy_from: "merge",
            deployments: vec![Deploy {
                id: "merge:1",
                version: None,
                digest: None,
                sha: Some("m1"),
                started_at: "2026-12-01T02:00:00Z",
                inferred: false,
            }],
            changes: vec![change(
                1,
                "2026-12-01T00:00:00Z",
                "2026-12-01T01:00:00Z",
                "2026-12-01T02:00:00Z",
                "m1",
            )],
            ..RepoIn::default()
        };
        let leads = leads(&repo);
        assert_eq!(leads[0].total, 2.0);
        assert_eq!(leads[0].deploy, 0.0);
    }

    #[test]
    fn 週ごとの数と変更障害率と復元時間() {
        let repo = RepoIn {
            deploy_from: "container",
            deployments: vec![
                d("d1", "v1.0.0", "2026-11-30T10:00:00Z"),
                d("d1b", "v1.0.0", "2026-11-30T11:00:00Z"),
                d("d2", "v1.1.0", "2026-12-01T10:00:00Z"),
                d("d3", "v1.1.1", "2026-12-08T10:00:00Z"),
            ],
            incidents: vec![
                // 数えない起こし直しに結ばれた障害は、その前の数えたデプロイ（d1）へ。
                IncidentIn {
                    started_at: "2026-11-30T12:00:00Z",
                    ended_at: Some("2026-11-30T14:00:00Z"),
                    caused_by: Some("d1b"),
                    inferred: false,
                },
                IncidentIn {
                    started_at: "2026-12-08T11:00:00Z",
                    ended_at: None,
                    caused_by: Some("d3"),
                    inferred: false,
                },
            ],
            ..RepoIn::default()
        };
        let (weeks, total) = weekly(&repo, "2026-11-30T00:00:00Z", "2026-12-14T00:00:00Z");
        assert_eq!(weeks.len(), 2);
        assert_eq!(weeks[0].week, "2026-W49");
        assert_eq!(weeks[0].monday, "2026-11-30");
        assert_eq!(weeks[0].numbers.deployments, 2);
        assert_eq!(weeks[0].numbers.failed_deployments, 1);
        assert_eq!(weeks[0].numbers.change_failure_rate, Some(0.5));
        assert_eq!(weeks[0].numbers.recovery_median_hours, Some(2.0));
        assert_eq!(weeks[1].week, "2026-W50");
        assert_eq!(weeks[1].numbers.deployments, 1);
        assert_eq!(weeks[1].numbers.change_failure_rate, Some(1.0));
        assert_eq!(
            weeks[1].numbers.recoveries, 0,
            "開いている障害は復元時間に入らない"
        );
        assert_eq!(total.deployments, 3);
        assert_eq!(total.failed_deployments, 2);
        let lv = levels(
            &total,
            span_weeks(
                "2026-11-30T00:00:00Z",
                "2026-12-14T00:00:00Z",
                Some("2026-11-30T10:00:00Z"),
                "2027-01-01T00:00:00Z",
            ),
        );
        assert_eq!(lv.deployment_frequency, Some(Level::High), "週 1.5 ほど");
        assert_eq!(lv.change_failure_rate, Some(Level::Low));
        assert_eq!(lv.recovery_time, Some(Level::High), "2 時間");
        assert_eq!(lv.lead_time, None, "変更が無い");
    }

    #[test]
    fn 頻度は元のある長さで割り_1_週より短くしない() {
        // 窓 12 週のうち、元は最後の 2 週だけ。
        let w = span_weeks(
            "2026-09-21T00:00:00Z",
            "2026-12-14T00:00:00Z",
            Some("2026-11-30T00:00:00Z"),
            "2026-12-20T00:00:00Z",
        );
        assert_eq!(w, Some(2.0));
        // 今が窓の中なら、今まで。始まったばかりは 1 週。
        let w = span_weeks(
            "2026-11-30T00:00:00Z",
            "2026-12-14T00:00:00Z",
            Some("2026-11-30T00:00:00Z"),
            "2026-12-01T00:00:00Z",
        );
        assert_eq!(w, Some(1.0));
        assert_eq!(
            span_weeks(
                "2026-11-30T00:00:00Z",
                "2026-12-07T00:00:00Z",
                None,
                "2026-12-08T00:00:00Z"
            ),
            None
        );
    }

    #[test]
    fn merge_の後の_review_は無いと扱う() {
        let repo = RepoIn {
            deploy_from: "merge",
            deployments: vec![Deploy {
                id: "m",
                version: None,
                digest: None,
                sha: Some("s"),
                started_at: "2026-12-01T01:00:00Z",
                inferred: false,
            }],
            changes: vec![ChangeIn {
                first_review_at: Some("2026-12-01T10:00:00Z"),
                ..change(
                    1,
                    "2026-12-01T00:00:00Z",
                    "2026-12-01T00:00:00Z",
                    "2026-12-01T01:00:00Z",
                    "s",
                )
            }],
            ..RepoIn::default()
        };
        let l = &leads(&repo)[0];
        assert_eq!(l.pickup, None);
        assert_eq!(l.review, 1.0);
    }

    #[test]
    fn 中央値と週() {
        assert_eq!(median(vec![]), None);
        assert_eq!(median(vec![3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(vec![4.0, 1.0, 2.0, 3.0]), Some(2.5));
        assert_eq!(week_of("2026-12-03T23:59:59Z").as_deref(), Some("2026-W49"));
        assert_eq!(week_of("2027-01-01T00:00:00Z").as_deref(), Some("2026-W53"));
    }
}
