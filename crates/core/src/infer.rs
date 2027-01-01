//! 推し量りと記し忘れの候補。DB も網も持たない。
//!
//! 推し量り（読む時に今の規則で作り、表には置かない。規則を直せば過去も直る）:
//! - デプロイ: container の repo で、起こし直しの記録が無い release は、release の公開の時に動き始めたと推し量る（id は tag）。
//! - 障害: 記し始めた時（repo の recordingSince。無ければ記していないとみなし、全て）より前に出た直しのバージョン（x.y.Z の Z が 1 以上）は、
//!   前のバージョン（それより小さい最も大きいバージョン）のデプロイの障害と推し量る。始まりは前のバージョンのデプロイの時。
//!   終わりは直しのバージョンのデプロイの時だが、前のバージョンの動いていた時間がそのまま復元の時間になるので、既定では復元時間に混ぜない
//!   （`with_inferred` の時だけ終わりを持たせる）。変更障害率には使う。
//! - `recorded_only` の時は、推し量りをみな使わない。
//!
//! 記し忘れの候補（記し始めた時より後の物だけ）:
//! - 直しのバージョンのデプロイで、記した障害に結ばれていない物（前のバージョンの障害の直しを、記し忘れたかもしれない）。
//! - 7 日を過ぎても閉じていない障害。
//! - バージョンの読めないデプロイ（digest だけで起こした）。
use std::collections::HashSet;

use crate::metrics::{Deploy, IncidentIn, RepoIn};
use crate::version::Version;

/// release の 1 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseIn<'a> {
    pub tag: &'a str,
    pub published_at: &'a str,
    /// この release から推し量るデプロイの id（`inferred:<tag>`。呼ぶ側が作って持つ。ほかの id と重ならない名の空間）。
    pub inferred_id: &'a str,
}

/// 推し量りの使い方。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// 推し量りをみな使わない（記した物だけで数える）。
    pub recorded_only: bool,
    /// 推し量りの障害を、復元時間にも混ぜる。
    pub with_inferred: bool,
}

/// 推し量りを足した数の元を返す（元は替えない）。`recorded_versions` は、記録のあるデプロイのバージョンを全て（取り消した
/// デプロイのバージョンも含む。取り消したバージョンを、release から推し量りで生き返らせないため）。
pub fn prepare<'a>(
    repo: &RepoIn<'a>,
    releases: &[ReleaseIn<'a>],
    recorded_versions: &[&str],
    recording_since: Option<&'a str>,
    options: Options,
) -> RepoIn<'a> {
    let mut out = repo.clone();
    if options.recorded_only {
        return out;
    }
    // 1. 推し量りのデプロイ（container の repo で、そのバージョンの記録が無い、記し始める前に公開した release）。
    //    記し始めた後の記録の無い release は「まだ起こしていない」物なので、推し量らない。
    if repo.deploy_from == "container" {
        let known: HashSet<Version> = recorded_versions
            .iter()
            .filter_map(|v| Version::parse(v))
            .collect();
        for r in releases
            .iter()
            .filter(|r| recording_since.is_none_or(|since| r.published_at < since))
        {
            let Some(v) = Version::parse(r.tag) else {
                continue;
            };
            if v.pre.is_none() && !known.contains(&v) {
                out.deployments.push(Deploy {
                    id: r.inferred_id,
                    version: Some(r.tag),
                    digest: None,
                    sha: None,
                    started_at: r.published_at,
                    inferred: true,
                });
            }
        }
    }
    // 2. 推し量りの障害（記し始める前の直しのバージョン）。
    let mut versions: Vec<(Version, &Deploy<'a>)> = Vec::new();
    for d in &out.deployments {
        if let Some(v) = d.version.and_then(Version::parse) {
            // 同じバージョンは、最初に動き始めたデプロイ。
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
    /// 直しのバージョンのデプロイで、記した障害に結ばれていない。
    FixWithoutIncident,
    /// 7 日を過ぎても閉じていない障害。
    OpenTooLong,
    /// バージョンの読めないデプロイ（digest だけ）。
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
    /// バージョン（直しのバージョンの候補）か digest（バージョンの読めない候補）。
    pub what: Option<&'a str>,
    /// 障害の番号（閉じていない候補）。
    pub incident: Option<i64>,
    /// 前のバージョン（直しのバージョンの候補。open で名指すバージョン）。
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
/// 直しのバージョンは、そのバージョンが記し始めた時より後に初めて出た時だけ（その前に release されていたバージョンの起こし直しは、新しい直しでない）。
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
                    // 同じバージョンの 2 度目の起こし直しは見ない（最初の物だけ）。
                    let first_of_version = !sorted[..i]
                        .iter()
                        .any(|e| e.version.and_then(Version::parse).as_ref() == Some(&v))
                        && !releases.iter().any(|r| {
                            r.published_at < since && Version::parse(r.tag).as_ref() == Some(&v)
                        });
                    // 前のバージョン: prepare と同じ規則（それより小さい中で最も大きい、正式のバージョン）。release も見る。
                    let previous: Option<&'a str> = sorted[..i]
                        .iter()
                        .filter_map(|e| e.version)
                        .chain(releases.iter().map(|r| r.tag))
                        .filter_map(|s| Version::parse(s).map(|p| (p, s)))
                        .filter(|(w, _)| w.pre.is_none() && *w < v)
                        .max_by(|a, b| a.0.cmp(&b.0))
                        .map(|(_, s)| s);
                    let previous_v = previous.and_then(Version::parse);
                    // 結ばれているか: 直したバージョンがこのバージョンの障害か、壊したデプロイのバージョンが前のバージョンの障害（起こし直しのどれでもよい）。
                    let linked = incidents.iter().any(|x| {
                        x.fixed_version.and_then(Version::parse).as_ref() == Some(&v)
                            || x.caused_by
                                .and_then(|id| deployments.iter().find(|e| e.id == id))
                                .and_then(|e| e.version.and_then(Version::parse))
                                .is_some_and(|w| Some(&w) == previous_v.as_ref())
                    });
                    if first_of_version && !linked {
                        out.push(Gap {
                            kind: GapKind::FixWithoutIncident,
                            at: d.started_at,
                            deployment_id: Some(d.id),
                            what: d.version,
                            incident: None,
                            previous_version: previous,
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

    fn r<'a>(tag: &'a str, at: &'a str, id: &'a str) -> ReleaseIn<'a> {
        ReleaseIn {
            tag,
            published_at: at,
            inferred_id: id,
        }
    }

    #[test]
    fn 起こし直しの無い_release_を推し量りのデプロイにし_直しのバージョンを障害にする() {
        let repo = RepoIn {
            deploy_from: "container",
            deployments: vec![d("roster:1", "v1.0.0", "2026-11-20T00:00:00Z")],
            ..RepoIn::default()
        };
        let releases = [
            r("v1.0.0", "2026-11-19T23:00:00Z", "inferred:v1.0.0"),
            r("v1.0.1", "2026-11-21T00:00:00Z", "inferred:v1.0.1"),
            r(
                "v1.1.0-rc.1",
                "2026-11-22T00:00:00Z",
                "inferred:v1.1.0-rc.1",
            ),
            r("v1.1.0", "2026-11-23T00:00:00Z", "inferred:v1.1.0"),
        ];
        let out = prepare(&repo, &releases, &["v1.0.0"], None, Options::default());
        let ids: Vec<&str> = out.deployments.iter().map(|d| d.id).collect();
        assert_eq!(
            ids,
            ["roster:1", "inferred:v1.0.1", "inferred:v1.1.0"],
            "記録のあるバージョンと pre-release は足さない"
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
            &["v1.0.0"],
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
            &["v1.0.0"],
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
        // 記し始めた後の直しのバージョンは、推し量らない（候補に出す）。
        let since = prepare(
            &repo,
            &releases,
            &["v1.0.0"],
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
            // v1.0.2 の直しは記してある（直したバージョンで）。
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
        // 記し始める前に release されていたバージョンの起こし直しは、新しい直しでない。
        let before = [ReleaseIn {
            tag: "v1.0.1",
            published_at: "2026-11-30T00:00:00Z",
            inferred_id: "inferred:v1.0.1",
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

    #[test]
    fn 候補の前のバージョンは正式のバージョンで_起こし直しのどれに結ばれていてもよい() {
        let ds = [
            d("a", "v1.0.0", "2026-12-01T00:00:00Z"),
            d("a2", "v1.0.0", "2026-12-01T06:00:00Z"),
            d("rc", "v1.0.1-rc.1", "2026-12-01T12:00:00Z"),
            d("b", "v1.0.1", "2026-12-02T00:00:00Z"),
        ];
        let since = Some("2026-11-30T00:00:00Z");
        let g = gaps(&ds, &[], &[], since, "2026-12-03T00:00:00Z");
        assert_eq!(g[0].what, Some("v1.0.1"));
        assert_eq!(
            g[0].previous_version,
            Some("v1.0.0"),
            "pre-release でなく正式のバージョン"
        );
        // 障害が前の方の起こし直し（a）に結ばれていても、前のバージョンの障害として結ばれている。
        let x = [RecordedIncident {
            number: 1,
            started_at: "2026-12-01T03:00:00Z",
            closed: true,
            caused_by: Some("a"),
            fixed_version: None,
        }];
        assert!(gaps(&ds, &x, &[], since, "2026-12-03T00:00:00Z").is_empty());
    }
}
