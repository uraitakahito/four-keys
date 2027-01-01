//! 障害を、壊したデプロイと終わりに結ぶ。
//!
//! - 壊したデプロイ: バージョンを名指せば、そのバージョンのデプロイのうち始まりより前で最後の物（無ければ、そのバージョンの最初の物）。
//!   名指さなければ、始まりより前にその repo で最後に動き始めたデプロイ（DevLake の規則）。
//! - 終わり: 閉じる時に直したバージョンを名指せば、そのバージョンのデプロイのうち始まりより後で最初の物が動き始めた時。
//!   名指さない・そのバージョンのデプロイがまだ無い時は、閉じた時。開いている間は無い。
//!   直したバージョンのデプロイが閉じた後に来れば、終わりはその時に替わる（閉じた時より後にもなる）。読む時に結ぶので、
//!   復元時間は、閉じた後でも替わりうる。
//!
//! 時刻は、DB に残す字（UTC・ミリ秒まで・24 字）で渡す。字の順で比べられる。

use crate::version::Version;

/// 結ぶ時に見るデプロイ（1 つの repo の物）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeploymentAt<'a> {
    pub id: &'a str,
    pub version: Option<&'a str>,
    pub started_at: &'a str,
}

/// 結ぶ障害。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncidentAt<'a> {
    pub started_at: &'a str,
    /// 開く時に名指した壊したバージョン。
    pub version: Option<&'a str>,
    pub closed_at: Option<&'a str>,
    /// 閉じる時に名指した直したバージョン。
    pub fixed_version: Option<&'a str>,
}

/// 壊したデプロイの id。`deployments` は 1 つの repo の物で、並びは問わない。
pub fn caused_by<'a>(
    incident: &IncidentAt<'_>,
    deployments: &[DeploymentAt<'a>],
) -> Option<&'a str> {
    match incident.version {
        Some(version) => {
            let same: Vec<&DeploymentAt<'a>> = deployments
                .iter()
                .filter(|d| d.version.is_some_and(|v| same_version(v, version)))
                .collect();
            same.iter()
                .filter(|d| d.started_at <= incident.started_at)
                .max_by_key(|d| (d.started_at, d.id))
                .or_else(|| same.iter().min_by_key(|d| (d.started_at, d.id)))
                .map(|d| d.id)
        }
        None => deployments
            .iter()
            .filter(|d| d.started_at <= incident.started_at)
            .max_by_key(|d| (d.started_at, d.id))
            .map(|d| d.id),
    }
}

/// 終わりの時刻。開いている間は無い。
pub fn ended_at<'a>(
    incident: &IncidentAt<'a>,
    deployments: &[DeploymentAt<'a>],
) -> Option<&'a str> {
    let closed_at = incident.closed_at?;
    let fixed = incident.fixed_version.and_then(|version| {
        deployments
            .iter()
            .filter(|d| d.version.is_some_and(|v| same_version(v, version)))
            .filter(|d| d.started_at >= incident.started_at)
            .min_by_key(|d| (d.started_at, d.id))
            .map(|d| d.started_at)
    });
    Some(fixed.unwrap_or(closed_at))
}

/// 頭の `v` の有る無しを問わず、同じバージョンか（読めないバージョンは字のまま比べる）。
pub fn same_version(a: &str, b: &str) -> bool {
    match (Version::parse(a), Version::parse(b)) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d<'a>(id: &'a str, version: &'a str, at: &'a str) -> DeploymentAt<'a> {
        DeploymentAt {
            id,
            version: Some(version),
            started_at: at,
        }
    }

    const T1: &str = "2026-12-01T00:00:00.000Z";
    const T2: &str = "2026-12-02T00:00:00.000Z";
    const T3: &str = "2026-12-03T00:00:00.000Z";
    const T4: &str = "2026-12-04T00:00:00.000Z";

    fn open(at: &str) -> IncidentAt<'_> {
        IncidentAt {
            started_at: at,
            version: None,
            closed_at: None,
            fixed_version: None,
        }
    }

    #[test]
    fn without_a_version_the_last_deployment_before_the_start_broke_it() {
        let ds = [
            d("a", "v1.0.0", T1),
            d("b", "v1.1.0", T2),
            d("c", "v1.1.1", T4),
        ];
        assert_eq!(caused_by(&open(T3), &ds), Some("b"));
        assert_eq!(caused_by(&open(T2), &ds), Some("b"), "同じ時刻は前に含む");
        assert_eq!(caused_by(&open("2026-11-30T00:00:00.000Z"), &ds), None);
    }

    #[test]
    fn a_named_version_wins_over_time() {
        let ds = [d("a", "v1.0.0", T1), d("b", "v1.1.0", T2)];
        let mut i = open(T3);
        i.version = Some("1.0.0");
        assert_eq!(caused_by(&i, &ds), Some("a"), "頭の v の有る無しを問わない");
        // 名指したバージョンが始まりより後にしか無ければ、そのバージョンの最初の物。
        let mut early = open("2026-11-30T00:00:00.000Z");
        early.version = Some("v1.1.0");
        assert_eq!(caused_by(&early, &ds), Some("b"));
        let mut unknown = open(T3);
        unknown.version = Some("v9.9.9");
        assert_eq!(caused_by(&unknown, &ds), None);
    }

    #[test]
    fn ends_when_the_fixed_version_started_or_when_closed() {
        let ds = [d("a", "v1.0.0", T1), d("b", "v1.0.1", T3)];
        let mut i = open(T2);
        assert_eq!(ended_at(&i, &ds), None, "開いている間は無い");
        i.closed_at = Some(T4);
        assert_eq!(ended_at(&i, &ds), Some(T4), "名指さなければ閉じた時");
        i.fixed_version = Some("v1.0.1");
        assert_eq!(
            ended_at(&i, &ds),
            Some(T3),
            "直したバージョンが動き始めた時"
        );
        i.fixed_version = Some("v1.0.2");
        assert_eq!(
            ended_at(&i, &ds),
            Some(T4),
            "直したバージョンのデプロイがまだ無ければ閉じた時"
        );
        // 始まりより前に動いた同じバージョンは、直したバージョンとしない。
        let early = [d("x", "v1.0.1", T1)];
        i.fixed_version = Some("v1.0.1");
        assert_eq!(ended_at(&i, &early), Some(T4));
    }
}
