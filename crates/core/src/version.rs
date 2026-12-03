//! release の tag と image の tag の版（`v1.2.3`・`1.2.3`・`v1.2.3-rc.1`）を読む。
//!
//! 推し量り（記し始める前の直しの版を、前の版の障害とみなす）と、デプロイの並べ替えに使う。

use std::cmp::Ordering;
use std::fmt;

/// 読んだ版。並びは semver と同じ（`1.2.3-rc.1` は `1.2.3` より前）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    /// `-` の後ろ（`rc.1` など）。無ければ正式の版。
    pub pre: Option<String>,
}

impl Version {
    /// 頭の `v` は有っても無くてもよい。`x.y.z` の 3 つの数が無い物と、余計な字（`+build` など）は読まない。
    pub fn parse(tag: &str) -> Option<Version> {
        let body = tag.strip_prefix('v').unwrap_or(tag);
        let (core, pre) = match body.split_once('-') {
            Some((core, pre)) if !pre.is_empty() => (core, Some(pre.to_owned())),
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

    /// 直しの版（`x.y.Z` の Z が 1 以上の正式の版）か。推し量りは、これを前の版の障害の直しとみなす。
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

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.cmp(b),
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
        assert!(v("v1.0.1") > v("v1.0.0"));
    }

    #[test]
    fn writes_back_without_v() {
        assert_eq!(v("v1.2.3-rc.1").to_string(), "1.2.3-rc.1");
    }
}
