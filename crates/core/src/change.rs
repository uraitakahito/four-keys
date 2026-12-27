//! merge した変更（PR）から読む物。
//!
//! 課題の Key は、AI の使用量（アクターの名と課題の Key）と変更を結べるように持つ。

/// branch の名か題から、課題の Key を読む。読む順:
/// 1. branch の名の初めの `/` の前（roster の決まりの `<Key を小文字に>/<段>`。`abc-12/impl` は `ABC-12`、`t-x7k2/impl` は `t-x7k2`、
///    ローカルの課題の `local-12/impl` は `local-12`（大文字にしない。`LOCAL-12` と Jira の Key に読まない））。
/// 2. 題の中の Jira の Key（`ABC-12`・`DEMO-345`。英大文字で始まる語 + `-` + 数）。
/// 3. 題の中の roster の課題の Key（`t-x7k2`。`t-` + 英小文字と数字の 4 字）か、ローカルの課題の Key（`local-12`。`local-` + 0 で始まらない数）。
///
/// 題の 2 は、`UTF-8` のような語も Key と読む（branch が決まりの形でない時だけの手がかり）。
pub fn issue_key(title: &str, head_ref: &str) -> Option<String> {
    head_ref
        .split_once('/')
        .and_then(|(head, _)| {
            if is_task(head) || is_local(head) {
                Some(head.to_owned())
            } else {
                let upper = head.to_ascii_uppercase();
                is_jira(&upper).then_some(upper)
            }
        })
        .or_else(|| words(title).find(|w| is_jira(w)).map(str::to_owned))
        .or_else(|| {
            words(title)
                .find(|w| is_task(w) || is_local(w))
                .map(str::to_owned)
        })
}

/// 英数字と `-` の続き（ほかの字で割る）。
fn words(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter(|w| !w.is_empty())
}

/// `ABC-12` の形: 英大文字で始まり英大文字と数字が続く頭・`-`・数。
fn is_jira(w: &str) -> bool {
    let Some((head, n)) = w.split_once('-') else {
        return false;
    };
    head.starts_with(|c: char| c.is_ascii_uppercase())
        && head
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && !n.is_empty()
        && n.bytes().all(|b| b.is_ascii_digit())
}

/// `t-x7k2` の形。
fn is_task(w: &str) -> bool {
    w.strip_prefix("t-").is_some_and(|rest| {
        rest.len() == 4
            && rest
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

/// `local-12` の形（roster が local-issues に作るローカルの課題の Key。小文字の `local-` と、0 で始まらない数）。
fn is_local(w: &str) -> bool {
    w.strip_prefix("local-").is_some_and(|n| {
        n.starts_with(|c: char| ('1'..='9').contains(&c)) && n.bytes().all(|b| b.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use super::issue_key;

    #[test]
    fn reads_the_branch_first_then_the_title() {
        assert_eq!(
            issue_key("ABC-12 段 3: server を置く", "abc-12/server").as_deref(),
            Some("ABC-12")
        );
        assert_eq!(
            issue_key("ABC-12 段 3", "x/y").as_deref(),
            Some("ABC-12"),
            "branch が決まりの形でなければ題"
        );
        assert_eq!(
            issue_key("roster の DEMO-345 を直す", "main").as_deref(),
            Some("DEMO-345")
        );
        assert_eq!(
            issue_key("t-x7k2: 図を直す", "a/b").as_deref(),
            Some("t-x7k2")
        );
        assert_eq!(
            issue_key("移行を直す", "abc-34/released").as_deref(),
            Some("ABC-34")
        );
        assert_eq!(
            issue_key("図を直す", "t-a1b2/stage-4").as_deref(),
            Some("t-a1b2")
        );
        assert_eq!(
            issue_key("Bump serde from 1.0 to 1.1", "dependabot/cargo/serde-1.1").as_deref(),
            None
        );
        assert_eq!(
            issue_key("UTF-8 を直す", "abc-56/utf8").as_deref(),
            Some("ABC-56"),
            "branch が先"
        );
    }

    #[test]
    fn reads_local_issue_keys_without_upper_casing() {
        assert_eq!(
            issue_key("図を直す", "local-12/impl").as_deref(),
            Some("local-12"),
            "LOCAL-12 と Jira の Key に読まない"
        );
        assert_eq!(
            issue_key("local-7: 段 1", "x/y").as_deref(),
            Some("local-7"),
            "branch が決まりの形でなければ題"
        );
        assert_eq!(
            issue_key("ABC-12 と local-7", "main").as_deref(),
            Some("ABC-12"),
            "題では Jira の Key が先"
        );
        assert_eq!(
            issue_key("図を直す", "local-012/impl").as_deref(),
            None,
            "0 で始まる番号は local の Key でない"
        );
        assert_eq!(issue_key("local-x を直す", "main").as_deref(), None);
    }
}
