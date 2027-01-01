//! container の image の参照（`ghcr.io/<owner>/<名>:v<バージョン>`・`…@sha256:<64 字>`・`…:v<バージョン>@sha256:<64 字>`）を、
//! 名・tag・digest に分ける。roster が送る起こし直しと、CLI の `four-keys deploy` が使う。

/// 分けた image の参照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRef {
    /// tag と digest を除いた名（`ghcr.io/uraitakahito/callboard`）。
    pub name: String,
    /// `:` の後ろ（`v2.1.0`）。無ければ空。
    pub tag: Option<String>,
    /// `@` の後ろ（`sha256:…`）。無ければ空。
    pub digest: Option<String>,
}

impl ImageRef {
    /// 名が空・tag も digest も無い・digest の形が違う物は読まない。
    /// `:` は、最後の `/` より後ろにある物だけを tag の区切りとする（`localhost:5000/x` の口の `:` と分ける）。
    pub fn parse(s: &str) -> Option<ImageRef> {
        let (rest, digest) = match s.split_once('@') {
            Some((rest, digest)) => {
                if !is_digest(digest) {
                    return None;
                }
                (rest, Some(digest.to_owned()))
            }
            None => (s, None),
        };
        let slash = rest.rfind('/').map_or(0, |i| i + 1);
        let (name, tag) = match rest[slash..].split_once(':') {
            Some((_, "")) => return None,
            Some((last, tag)) => (format!("{}{last}", &rest[..slash]), Some(tag.to_owned())),
            None => (rest.to_owned(), None),
        };
        if name.is_empty() || name.ends_with('/') || (tag.is_none() && digest.is_none()) {
            return None;
        }
        Some(ImageRef { name, tag, digest })
    }

    /// 名の最後の部分（`ghcr.io/uraitakahito/callboard` の `callboard`）。
    pub fn last(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or(&self.name)
    }
}

/// `sha256:` と 64 字の小文字の 16 進。
pub fn is_digest(s: &str) -> bool {
    s.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: &str = "sha256:b59d1262b3352bfdb83a1df61a9122efd20db151e27fa54e802361be6eccf74e";

    #[test]
    fn splits_the_three_forms() {
        let tag = ImageRef::parse("ghcr.io/uraitakahito/callboard:v2.1.0").unwrap();
        assert_eq!(tag.name, "ghcr.io/uraitakahito/callboard");
        assert_eq!(tag.tag.as_deref(), Some("v2.1.0"));
        assert_eq!(tag.digest, None);
        assert_eq!(tag.last(), "callboard");

        let digest = ImageRef::parse(&format!("ghcr.io/uraitakahito/authzdesk@{D}")).unwrap();
        assert_eq!(digest.name, "ghcr.io/uraitakahito/authzdesk");
        assert_eq!(digest.tag, None);
        assert_eq!(digest.digest.as_deref(), Some(D));

        let both = ImageRef::parse(&format!("ghcr.io/uraitakahito/pagetray:v2.1.0@{D}")).unwrap();
        assert_eq!(both.tag.as_deref(), Some("v2.1.0"));
        assert_eq!(both.digest.as_deref(), Some(D));
    }

    #[test]
    fn keeps_a_port_in_the_name() {
        let r = ImageRef::parse("localhost:5000/x/y:v1.0.0").unwrap();
        assert_eq!(r.name, "localhost:5000/x/y");
        assert_eq!(r.tag.as_deref(), Some("v1.0.0"));
    }

    #[test]
    fn refuses_what_it_cannot_split() {
        for s in [
            "",
            "ghcr.io/uraitakahito/callboard",
            "ghcr.io/uraitakahito/callboard:",
            "ghcr.io/uraitakahito/callboard@sha256:abc",
            ":v1.0.0",
            "ghcr.io/uraitakahito/:v1.0.0",
        ] {
            assert_eq!(ImageRef::parse(s), None, "{s}");
        }
    }
}
