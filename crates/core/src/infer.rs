//! 推し量りと記し忘れの候補（plan-2 の 6 章・段 7）。DB も網も持たない。
//!
//! 推し量り（読む時に今の規則で作り、表には置かない。規則を直せば過去も直る）:
//! - デプロイ: container の repo で、起こし直しの記録が無い release は、release の公開の時に動き始めたと推し量る（id は tag）。
//! - 障害: 記し始めた時（repo の recordingSince。無ければ記していないとみなし、みな）より前に出た直しの版（x.y.Z の Z が 1 以上）は、
//!   前の版（それより小さい最も大きい版）のデプロイの障害と推し量る。始まりは前の版のデプロイの時。
//!   終わりは直しの版のデプロイの時だが、前の版の動いていた時間がそのまま復元の時間になるので、既定では復元時間に混ぜない
//!   （`with_inferred` の時だけ終わりを持たせる）。変更障害率には使う。
//! - `recorded_only` の時は、推し量りをみな使わない。
//!
//! 記し忘れの候補（記し始めた時より後の物だけ）:
//! - 直しの版のデプロイで、記した障害に結ばれていない物（前の版の障害の直しを、記し忘れたかもしれない）。
//! - 7 日を過ぎても閉じていない障害。
//! - 版の読めないデプロイ（digest だけで起こした）。
use std::collections::HashSet;

use crate::metrics::{Deploy, IncidentIn, RepoIn};
use crate::version::Version;

/// release の 1 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseIn<'a> {
    pub tag: &'a str,
    pub published_at: &'a str,
}

/// 推し量りの使い方。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// 推し量りをみな使わない（記した物だけで数える）。
    pub recorded_only: bool,
    /// 推し量りの障害を、復元時間にも混ぜる。
    pub with_inferred: bool,
}

/// 推し量りを足した数の元を返す（元は替えない）。
pub fn prepare<'a>(
    repo: &RepoIn<'a>,
    releases: &[ReleaseIn<'a>],
    recording_since: Option<&'a str>,
    options: Options,
) -> RepoIn<'a> {
    let mut out = repo.clone();
    if options.recorded_only {
        return out;
    }
    // 1. 推し量りのデプロイ（container の repo で、その版の記録が無い release）。
    if repo.deploy_from == "container" {
        let known: HashSet<Version> = repo
            .deployments
            .iter()
            .filter_map(|d| d.version.and_then(Version::parse))
            .collect();
        for r in releases {
            let Some(v) = Version::parse(r.tag) else {
                continue;
            };
            if v.pre.is_none() && !known.contains(&v) {
                out.deployments.push(Deploy {
                    id: r.tag,
                    version: Some(r.tag),
                    digest: None,
                    sha: None,
                    started_at: r.published_at,
                    inferred: true,
                });
            }
        }
    }
    // 2. 推し量りの障害（記し始める前の直しの版）。
    let mut versions: Vec<(Version, &Deploy<'a>)> = Vec::new();
    for d in &out.deployments {
        if let Some(v) = d.version.and_then(Version::parse) {
            // 同じ版は、最初に動き始めたデプロイ。
            match versions.iter_mut().find(|(w, _)| *w == v) {
                Some((_, first)) if (d.started_at, d.id) < (first.started_at, first.id) => {
                    *first = d
                }
                Some(_) => {}
                None => versions.push((v, d)),
            }
        }
    }
    versions.sort_by(|a, b| a.0.cmp(&b.0));
    let mut inferred = Vec::new();
    for (i, (v, fix)) in versions.iter().enumerate() {
        if !v.is_fix() || recording_since.is_some_and(|since| fix.started_at >= since) {
            continue;
        }
        let Some((_, broken)) = versions[..i].iter().rev().find(|(w, _)| w.pre.is_none()) else {
            continue;
        };
        inferred.push(IncidentIn {
            started_at: broken.started_at,
            ended_at: options.with_inferred.then_some(fix.started_at),
            caused_by: Some(broken.id),
            inferred: true,
        });
    }
    out.incidents.extend(inferred);
    out
}

/// 記し忘れの候補の種類。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GapKind {
    /// 直しの版のデプロイで、記した障害に結ばれていない。
    FixWithoutIncident,
    /// 7 日を過ぎても閉じていない障害。
    OpenTooLong,
    /// 版の読めないデプロイ（digest だけ）。
    UnknownVersion,
}

impl GapKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            GapKind::FixWithoutIncident => "fix-without-incident",
            GapKind::OpenTooLong => "open-too-long",
            GapKind::UnknownVersion => "unknown-version",
        }
    }
}

/// 記し忘れの候補 1 つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap<'a> {
    pub kind: GapKind,
    /// 時刻（デプロイが動き始めた時か、障害の始まり）。
    pub at: &'a str,
    /// デプロイの id（障害の候補は空）。
    pub deployment_id: Option<&'a str>,
    /// 版（直しの版の候補）か digest（版の読めない候補）。
    pub what: Option<&'a str>,
    /// 障害の番号（閉じていない候補）。
    pub incident: Option<i64>,
    /// 前の版（直しの版の候補。open で名指す版）。
    pub previous_version: Option<&'a str>,
}

/// 記した障害の 1 つ（候補を見るための形）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedIncident<'a> {
    pub number: i64,
    pub started_at: &'a str,
    pub closed: bool,
    pub caused_by: Option<&'a str>,
    pub fixed_version: Option<&'a str>,
}

/// 記し忘れの候補（記し始めた時より後の物だけ。記し始めた時が無ければ、7 日を過ぎた障害だけ）。`now` は字の時刻。
/// 直しの版は、その版が記し始めた時より後に初めて出た時だけ（その前に release されていた版の起こし直しは、新しい直しでない）。
pub fn gaps<'a>(
    deployments: &[Deploy<'a>],
    incidents: &[RecordedIncident<'a>],
    releases: &[ReleaseIn<'a>],
    recording_since: Option<&'a str>,
    now: &str,
) -> Vec<Gap<'a>> {
    let mut out = Vec::new();
    if let Some(since) = recording_since {
        let mut sorted: Vec<&Deploy<'a>> = deployments.iter().filter(|d| !d.inferred).collect();
        sorted.sort_by(|a, b| (a.started_at, a.id).cmp(&(b.started_at, b.id)));
        for (i, d) in sorted.iter().enumerate() {
            if d.started_at < since {
                continue;
            }
            match d.version.and_then(Version::parse) {
                None if d.version.is_none() && d.digest.is_some() => out.push(Gap {
                    kind: GapKind::UnknownVersion,
                    at: d.started_at,
                    deployment_id: Some(d.id),
                    what: d.digest,
                    incident: None,
                    previous_version: None,
                }),
                Some(v) if v.is_fix() => {
                    // 同じ版の 2 度目の起こし直しは見ない（最初の物だけ）。
                    let first_of_version = !sorted[..i]
                        .iter()
                        .any(|e| e.version.and_then(Version::parse).as_ref() == Some(&v))
                        && !releases.iter().any(|r| {
                            r.published_at < since && Version::parse(r.tag).as_ref() == Some(&v)
                        });
                    let previous = sorted[..i]
                        .iter()
                        .rev()
                        .find(|e| e.version.and_then(Version::parse).is_some_and(|w| w < v));
                    let linked = incidents.iter().any(|x| {
                        x.fixed_version.and_then(Version::parse).as_ref() == Some(&v)
                            || previous.is_some_and(|p| x.caused_by == Some(p.id))
                    });
                    if first_of_version && !linked {
                        out.push(Gap {
                            kind: GapKind::FixWithoutIncident,
                            at: d.started_at,
                            deployment_id: Some(d.id),
                            what: d.version,
                            incident: None,
                            previous_version: previous.and_then(|p| p.version),
                        });
                    }
                }
                _ => {}
            }
        }
    }
    for x in incidents.iter().filter(|x| !x.closed) {
        if crate::metrics::hours(x.started_at, now).is_some_and(|h| h > 24.0 * 7.0) {
            out.push(Gap {
                kind: GapKind::OpenTooLong,
                at: x.started_at,
                deployment_id: None,
                what: None,
                incident: Some(x.number),
                previous_version: None,
            });
        }
    }
    out.sort_by(|a, b| a.at.cmp(b.at));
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

    fn r<'a>(tag: &'a str, at: &'a str) -> ReleaseIn<'a> {
        ReleaseIn {
            tag,
            published_at: at,
        }
    }

    #[test]
    fn 起こし直しの無い_release_を推し量りのデプロイにし_直しの版を障害にする() {
        let repo = RepoIn {
            deploy_from: "container",
            deployments: vec![d("roster:1", "v1.0.0", "2026-11-20T00:00:00Z")],
            ..RepoIn::default()
        };
        let releases = [
            r("v1.0.0", "2026-11-19T23:00:00Z"),
            r("v1.0.1", "2026-11-21T00:00:00Z"),
            r("v1.1.0-rc.1", "2026-11-22T00:00:00Z"),
            r("v1.1.0", "2026-11-23T00:00:00Z"),
        ];
        let out = prepare(&repo, &releases, None, Options::default());
        let ids: Vec<&str> = out.deployments.iter().map(|d| d.id).collect();
        assert_eq!(
            ids,
            ["roster:1", "v1.0.1", "v1.1.0"],
            "記録のある版と pre-release は足さない"
        );
        assert_eq!(out.incidents.len(), 1);
        assert_eq!(out.incidents[0].caused_by, Some("roster:1"));
        assert_eq!(out.incidents[0].started_at, "2026-11-20T00:00:00Z");
        assert_eq!(
            out.incidents[0].ended_at, None,
            "既定では復元時間に混ぜない"
        );
        assert!(out.incidents[0].inferred);

        let with = prepare(
            &repo,
            &releases,
            None,
            Options {
                with_inferred: true,
                ..Options::default()
            },
        );
        assert_eq!(with.incidents[0].ended_at, Some("2026-11-21T00:00:00Z"));
        let recorded = prepare(
            &repo,
            &releases,
            None,
            Options {
                recorded_only: true,
                ..Options::default()
            },
        );
        assert_eq!(
            (recorded.deployments.len(), recorded.incidents.len()),
            (1, 0)
        );
        // 記し始めた後の直しの版は、推し量らない（候補に出す）。
        let since = prepare(
            &repo,
            &releases,
            Some("2026-11-20T12:00:00Z"),
            Options::default(),
        );
        assert!(since.incidents.is_empty());
    }

    #[test]
    fn 記し忘れの候補() {
        let ds = [
            d("a", "v1.0.0", "2026-12-01T00:00:00Z"),
            d("b", "v1.0.1", "2026-12-02T00:00:00Z"),
            d("b2", "v1.0.1", "2026-12-02T01:00:00Z"),
            d("c", "v1.0.2", "2026-12-03T00:00:00Z"),
            Deploy {
                id: "x",
                version: None,
                digest: Some("sha256:00"),
                sha: None,
                started_at: "2026-12-03T01:00:00Z",
                inferred: false,
            },
        ];
        let incidents = [
            // v1.0.2 の直しは記してある（直した版で）。
            RecordedIncident {
                number: 1,
                started_at: "2026-12-02T12:00:00Z",
                closed: true,
                caused_by: Some("b"),
                fixed_version: Some("v1.0.2"),
            },
            RecordedIncident {
                number: 2,
                started_at: "2026-11-20T00:00:00Z",
                closed: false,
                caused_by: None,
                fixed_version: None,
            },
        ];
        let gaps = gaps(
            &ds,
            &incidents,
            &[],
            Some("2026-12-01T12:00:00Z"),
            "2026-12-04T00:00:00Z",
        );
        let kinds: Vec<(&str, Option<&str>, Option<i64>)> = gaps
            .iter()
            .map(|g| (g.kind.as_str(), g.what, g.incident))
            .collect();
        assert_eq!(
            kinds,
            [
                ("open-too-long", None, Some(2)),
                ("fix-without-incident", Some("v1.0.1"), None),
                ("unknown-version", Some("sha256:00"), None),
            ]
        );
        assert_eq!(gaps[1].previous_version, Some("v1.0.0"));
        assert_eq!(
            super::gaps(&ds, &[], &[], None, "2026-12-04T00:00:00Z"),
            vec![],
            "記し始めた時が無ければ、デプロイの候補は出さない"
        );
        // 記し始める前に release されていた版の起こし直しは、新しい直しでない。
        let before = [ReleaseIn {
            tag: "v1.0.1",
            published_at: "2026-11-30T00:00:00Z",
        }];
        let g = super::gaps(
            &ds,
            &incidents,
            &before,
            Some("2026-12-01T12:00:00Z"),
            "2026-12-04T00:00:00Z",
        );
        assert!(g.iter().all(|g| g.what != Some("v1.0.1")), "{g:?}");
    }
}
