//! release の tag と image の tag のバージョン（`v1.2.3`・`1.2.3`・`v1.2.3-rc.1`）を読む。
//!
//! 推し量り（記し始める前の直しのバージョンを、前のバージョンの障害とみなす）と、デプロイの並べ替えに使う。

use std::cmp::Ordering;
use std::fmt;

/// 読んだバージョン。並びは semver と同じ（`1.2.3-rc.1` は `1.2.3` より前）。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    /// `-` の後ろ（`rc.1` など）。無ければ正式のバージョン。
    pub pre: Option<String>,
}

impl Version {
    /// 頭の `v` は有っても無くてもよい。`x.y.z` の 3 つの数が無い物と、余計な字（`+build` など）は読まない。
    /// `-` の後ろは、`.` で割った部分がどれも空でなく `[0-9A-Za-z-]` だけで、数だけの部分は頭に 0 が無い時だけ読む（semver と同じ）。
    pub fn parse(tag: &str) -> Option<Version> {
        let body = tag.strip_prefix('v').unwrap_or(tag);
        let (core, pre) = match body.split_once('-') {
            Some((core, pre)) if pre.split('.').all(pre_part) => (core, Some(pre.to_owned())),
            Some(_) => return None,
            None => (body, None),
        };
        let mut parts = core.split('.');
        let major = number(parts.next()?)?;
        let minor = number(parts.next()?)?;
        let patch = number(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        Some(Version {
            major,
            minor,
            patch,
            pre,
        })
    }

    /// 直しのバージョン（`x.y.Z` の Z が 1 以上の正式のバージョン）か。推し量りは、これを前のバージョンの障害の直しとみなす。
    pub fn is_fix(&self) -> bool {
        self.patch > 0 && self.pre.is_none()
    }
}

/// 頭に 0 の付いた数（`01`）は読まない（semver と同じ）。
fn number(s: &str) -> Option<u64> {
    if s.is_empty() || (s.len() > 1 && s.starts_with('0')) || !s.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    s.parse().ok()
}

/// pre-release の部分 1 つ: 空でなく `[0-9A-Za-z-]` だけで、数だけなら頭に 0 が無い。
fn pre_part(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && (!s.bytes().all(|b| b.is_ascii_digit()) || number(s).is_some())
}

/// pre-release の並び（semver の規則）: `.` で割った部分ごとに、両方数なら数で、片方だけ数なら数が前、両方字なら字で比べる。
/// 共通の部分が同じなら、部分の少ない方が前（`alpha` < `alpha.1`）。
fn cmp_pre(a: &str, b: &str) -> Ordering {
    let mut a = a.split('.');
    let mut b = b.split('.');
    loop {
        match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let order = match (number(x), number(y)) {
                    (Some(x), Some(y)) => x.cmp(&y),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => x.cmp(y),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => cmp_pre(a, b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = &self.pre {
            write!(f, "-{pre}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap_or_else(|| panic!("読めない: {s}"))
    }

    #[test]
    fn reads_with_and_without_v() {
        assert_eq!(
            v("v1.2.3"),
            Version {
                major: 1,
                minor: 2,
                patch: 3,
                pre: None
            }
        );
        assert_eq!(v("1.2.3"), v("v1.2.3"));
        assert_eq!(v("v2.0.0-rc.1").pre.as_deref(), Some("rc.1"));
    }

    #[test]
    fn refuses_what_is_not_a_version() {
        for s in [
            "",
            "v",
            "1.2",
            "1.2.3.4",
            "v1.2.x",
            "01.2.3",
            "1.2.3-",
            "latest",
            "sha256:abc",
            "1.2.3+build",
            "1.2.3-rc.1+build",
            "1.2.3-rc..1",
            "1.2.3-01",
            "1.2.3-rc.01",
        ] {
            assert_eq!(Version::parse(s), None, "{s}");
        }
    }

    #[test]
    fn fix_is_a_released_patch() {
        assert!(v("v2.1.1").is_fix());
        assert!(!v("v2.1.0").is_fix());
        assert!(!v("v2.1.1-rc.1").is_fix());
    }

    #[test]
    fn orders_like_semver() {
        assert!(v("v1.9.0") < v("v1.10.0"));
        assert!(v("v2.0.0-rc.1") < v("v2.0.0"));
        assert!(v("v2.0.0-rc.1") < v("v2.0.0-rc.2"));
        assert!(v("v2.0.0-rc.9") < v("v2.0.0-rc.10"));
        assert!(v("v1.0.0-alpha") < v("v1.0.0-alpha.1"));
        assert!(v("v1.0.0-1") < v("v1.0.0-alpha"));
        assert!(v("v1.0.0-alpha.beta") < v("v1.0.0-beta"));
        assert!(v("v1.0.1") > v("v1.0.0"));
    }

    #[test]
    fn writes_back_without_v() {
        assert_eq!(v("v1.2.3-rc.1").to_string(), "1.2.3-rc.1");
    }
}
