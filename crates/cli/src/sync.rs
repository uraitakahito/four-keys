//! 取り込み（`four-keys sync`・`four-keys init --since`）。GitHub は手元の `gh api`（`gh` の token）で、git の履歴は
//! repo ごとの bare clone で読み、server に送る（server は秘密を持たない）。
//!
//! repo ごとに:
//! 1. bare clone を作るか取り直す（`<git の置き場>/<owner>/<name>.git`）。
//! 2. merge した変更（既定の branch へ merge した PR）を、前の回の印（merge の時）の少し前から取って送る。
//! 3. release（下書きでも pre-release でもない物）を取り、tag の commit を手元の git で引いて送る。
//! 4. deploy_from が merge なら merge を、release なら release をデプロイとして送る（container は roster と CLI が送る）。
//! 5. デプロイを動き始めた順に並べ、前に動いたバージョンと違う commit の間の commit を、手元の git で出して送る。
//! 6. 種類ごとに、取り込みの回を記す（changes の印は、merge のデプロイを送り終えた後）。
//!
//! 1 つの変わった物（バージョンと読めない tag・付け替えた tag・手元に無い commit）は、数えて飛ばし、repo の取り込みを止めない。
use std::collections::HashMap;
use std::fmt::Write as _;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use aws_smithy_types::DateTime;
use four_keys_client::Client;
use four_keys_client::types::{Change, Deployment, Release};
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use four_keys_core::image::ImageRef;
use four_keys_core::version::Version;

use crate::{Failure, sdk};

/// 1 度に送る数（定義の上限 500 より小さく）。
const BATCH: usize = 200;

type Boxed<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// 外の命令（gh と git）。試験は作り物を渡す。
pub trait Tools: Sync {
    /// `gh <args>` の標準出力。
    fn gh<'a>(&'a self, args: &'a [String]) -> Boxed<'a, String>;
    /// `git <args>` の標準出力（`dir` で打つ。無ければ今の folder）。
    fn git<'a>(&'a self, dir: Option<&'a Path>, args: &'a [String]) -> Boxed<'a, String>;
}

/// 本物の gh と git を、tokio の process で打つ（糸を塞がない）。
pub struct Real;

impl Tools for Real {
    fn gh<'a>(&'a self, args: &'a [String]) -> Boxed<'a, String> {
        Box::pin(run("gh", None, args))
    }
    fn git<'a>(&'a self, dir: Option<&'a Path>, args: &'a [String]) -> Boxed<'a, String> {
        Box::pin(run("git", dir, args))
    }
}

async fn run(program: &str, dir: Option<&Path>, args: &[String]) -> Result<String, String> {
    let mut command = tokio::process::Command::new(program);
    // git が端末で名や pass を聞いて止まらないように（clone は公開の repo だけを読む）。
    command
        .args(args)
        .kill_on_drop(true)
        .env("GIT_TERMINAL_PROMPT", "0");
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    let out = command
        .output()
        .await
        .map_err(|e| format!("{program} を起こせない: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "{program} {} が落ちた（{}）: {}",
            args.first().map_or("", String::as_str),
            out.status,
            err.trim()
        ));
    }
    String::from_utf8(out.stdout).map_err(|_| format!("{program} の出力が UTF-8 でない"))
}

/// 取り込みの設定。
pub struct Options {
    /// この repo だけ（`owner/name`）。無ければ足した repo みな。
    pub repo: Option<String>,
    /// この時より後に merge した変更から取る（init）。無ければ前の回の印から。
    pub since: Option<DateTime>,
    /// bare clone の置き場。
    pub git_dir: PathBuf,
}

/// 既定の bare clone の置き場（`$XDG_DATA_HOME/four-keys/git` か `~/.local/share/four-keys/git`）。
pub fn default_git_dir() -> Result<PathBuf, Failure> {
    if let Ok(dir) = std::env::var("XDG_DATA_HOME") {
        return Ok(PathBuf::from(dir).join("four-keys").join("git"));
    }
    let home = std::env::var("HOME")
        .map_err(|_| Failure("HOME が無い（--git-dir で置き場を書く）".to_owned()))?;
    Ok(PathBuf::from(home).join(".local/share/four-keys/git"))
}

/// 足した repo を（絞って）みな取り込み、人に見せる字を返す。1 つの repo が落ちても、ほかは続ける。
pub async fn sync(
    client: &Client,
    tools: &dyn Tools,
    options: &Options,
    now: OffsetDateTime,
) -> Result<String, Failure> {
    let repos = client
        .list_repos()
        .send()
        .await
        .map_err(|e| sdk("repo の一覧", e))?;
    let targets: Vec<_> = repos
        .repos()
        .iter()
        .filter(|r| options.repo.as_deref().is_none_or(|name| r.name() == name))
        .collect();
    if targets.is_empty() {
        return Err(Failure(match &options.repo {
            Some(name) => format!("repo {name} は無い（four-keys repo list で見る）"),
            None => "repo が無い（four-keys repo add で足す）".to_owned(),
        }));
    }
    let mut out = String::new();
    let mut failed = 0;
    for repo in targets {
        match one(client, tools, options, repo.name(), repo.deploy_from(), now).await {
            Ok(line) => {
                let _ = writeln!(out, "{}: {line}", repo.name());
            }
            Err(e) => {
                failed += 1;
                let _ = writeln!(out, "{}: 落ちた: {e}", repo.name());
            }
        }
    }
    if failed > 0 {
        return Err(Failure(format!(
            "{out}{failed} つの repo が落ちた（ほかは取り込んだ）"
        )));
    }
    Ok(out)
}

/// 前の回の印から、少し戻して読む（ページを読む間に、読み終えたページへ動いた PR を次の回で拾うため。2 度目は server が足さない）。
const OVERLAP_SECONDS: i64 = 10 * 60;

/// 1 回の取り込みで数えた物。
#[derive(Default)]
struct Tally {
    changes: usize,
    added: i32,
    other_branch: usize,
    releases: usize,
    unreadable_tags: usize,
    deployed: usize,
    not_version: usize,
    conflicts: usize,
    linked: usize,
    unlinked: usize,
    no_sha: usize,
    packages_unread: usize,
}

impl Tally {
    fn line(&self) -> String {
        let mut s = format!(
            "変更 {} 件（新しく {}）・release {} 件・デプロイとして送った {} 件・commit を結んだデプロイ {}",
            self.changes, self.added, self.releases, self.deployed, self.linked
        );
        for (n, what) in [
            (self.other_branch, "既定でない branch への merge を除いた"),
            (self.unreadable_tags, "commit を引けない tag を飛ばした"),
            (
                self.not_version,
                "バージョンと読めない tag の release を飛ばした",
            ),
            (self.conflicts, "前と中身の違うデプロイ（409）を飛ばした"),
            (self.unlinked, "commit を結べなかったデプロイ"),
            (self.no_sha, "sha の読めないデプロイ"),
            (
                self.packages_unread,
                "ghcr の packages を読めなかった（gh auth refresh -s read:packages）",
            ),
        ] {
            if n > 0 {
                let _ = write!(s, "・{what} {n}");
            }
        }
        s
    }
}

async fn one(
    client: &Client,
    tools: &dyn Tools,
    options: &Options,
    name: &str,
    deploy_from: &str,
    now: OffsetDateTime,
) -> Result<String, String> {
    let started = to_dt(now)?;
    let (owner, repo) = name
        .split_once('/')
        .ok_or("repo の名が owner/name でない")?;
    let git = clone(tools, &options.git_dir, owner, repo).await?;
    let mut tally = Tally::default();

    // 2. merge した変更（前の回の印から少し戻して）。
    let state = client
        .get_sync_state()
        .owner(owner)
        .name(repo)
        .send()
        .await
        .map_err(|e| sdk("取り込みの今", e).0)?;
    let cursor = state
        .runs()
        .iter()
        .find(|r| r.kind() == "changes")
        .and_then(|r| r.cursor())
        .map(|c| {
            DateTime::from_str(c, aws_smithy_types::date_time::Format::DateTime)
                .map_err(|e| format!("前の回の印を読めない: {e}"))
        })
        .transpose()?;
    let since = match (options.since, cursor) {
        (Some(since), _) => since,
        (None, Some(cursor)) => DateTime::from_secs(cursor.secs() - OVERLAP_SECONDS),
        (None, None) => {
            return Err("前の回が無い。初めは four-keys init --since <日> で取る".to_owned());
        }
    };
    let (changes, other_branch) = merged_changes(tools, owner, repo, &since).await?;
    tally.changes = changes.len();
    tally.other_branch = other_branch;
    for batch in changes.chunks(BATCH) {
        let out = client
            .put_changes()
            .owner(owner)
            .name(repo)
            .set_changes(Some(batch.to_vec()))
            .send()
            .await
            .map_err(|e| sdk("変更を送る", e).0)?;
        tally.added += out.added();
    }

    // 3. release（commit を引けない tag は飛ばす）。
    let (releases, unreadable) = releases(tools, &git, owner, repo).await?;
    tally.releases = releases.len();
    tally.unreadable_tags = unreadable;
    for batch in releases.chunks(BATCH) {
        client
            .put_releases()
            .owner(owner)
            .name(repo)
            .set_releases(Some(batch.to_vec()))
            .send()
            .await
            .map_err(|e| sdk("release を送る", e).0)?;
    }
    let latest = releases
        .iter()
        .max_by_key(|r| r.published_at().as_nanos())
        .map(|r| r.tag().to_owned());
    record(
        client,
        owner,
        repo,
        "releases",
        latest,
        &started,
        now,
        &format!("{} 件", releases.len()),
    )
    .await?;

    // 4. merge・release をデプロイとして送る（前と中身の違う物は飛ばして続ける）。
    match deploy_from {
        "merge" => {
            for c in &changes {
                let id = format!("merge:{owner}.{repo}:{}", c.number());
                match put_deployment(
                    client,
                    &id,
                    name,
                    None,
                    c.merge_sha(),
                    c.merged_at(),
                    "merge",
                )
                .await?
                {
                    Sent::Ok => tally.deployed += 1,
                    Sent::Conflict => tally.conflicts += 1,
                }
            }
        }
        "release" => {
            for r in &releases {
                if Version::parse(r.tag()).is_none() {
                    tally.not_version += 1;
                    continue;
                }
                let id = bounded_id(&format!("release:{owner}.{repo}:{}", r.tag()));
                match put_deployment(
                    client,
                    &id,
                    name,
                    Some(r.tag()),
                    r.sha(),
                    r.published_at(),
                    "release",
                )
                .await?
                {
                    Sent::Ok => tally.deployed += 1,
                    Sent::Conflict => tally.conflicts += 1,
                }
            }
        }
        _ => {}
    }

    // changes の印は、merge のデプロイを送り終えた後に記す（途中で落ちても、次の回がその merge を読み直す）。
    let newest = changes
        .iter()
        .map(Change::merged_at)
        .max()
        .copied()
        .unwrap_or(since);
    let newest = if newest.as_nanos() < since.as_nanos() {
        since
    } else {
        newest
    };
    record(
        client,
        owner,
        repo,
        "changes",
        Some(newest.to_string()),
        &started,
        now,
        &format!("{} 件（新しく {}）", tally.changes, tally.added),
    )
    .await?;

    // 5. デプロイの間の commit（結べない組は数えて続ける）。
    deployment_commits(
        client,
        tools,
        &git,
        name,
        deploy_from,
        &releases,
        &mut tally,
    )
    .await?;
    record(
        client,
        owner,
        repo,
        "commits",
        None,
        &started,
        now,
        &format!(
            "デプロイ {} つに commit を結んだ（結べなかった {}・sha の読めない {}）",
            tally.linked, tally.unlinked, tally.no_sha
        ),
    )
    .await?;
    Ok(tally.line())
}

/// id が定義の上限（128 字）を越えるなら、後ろを短い hash にする。
fn bounded_id(id: &str) -> String {
    if id.len() <= 128 {
        return id.to_owned();
    }
    let head: String = id.chars().take(100).collect();
    let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("{head}:{hash:016x}")
}

/// bare clone を作るか、取り直す（tag は付け替えも取り直す）。
async fn clone(tools: &dyn Tools, root: &Path, owner: &str, repo: &str) -> Result<PathBuf, String> {
    let dir = root.join(owner).join(format!("{repo}.git"));
    if tokio::fs::try_exists(dir.join("HEAD"))
        .await
        .unwrap_or(false)
    {
        let args = strings(&[
            "fetch",
            "--quiet",
            "--prune",
            "origin",
            "+refs/heads/*:refs/heads/*",
            "+refs/tags/*:refs/tags/*",
        ]);
        tools.git(Some(&dir), &args).await?;
    } else {
        let args = vec![
            "clone".to_owned(),
            "--bare".to_owned(),
            "--quiet".to_owned(),
            "--filter=blob:none".to_owned(),
            format!("https://github.com/{owner}/{repo}.git"),
            dir.to_string_lossy().into_owned(),
        ];
        tools.git(None, &args).await?;
    }
    Ok(dir)
}

const CHANGES_QUERY: &str = "query($owner: String!, $name: String!, $endCursor: String) {
  repository(owner: $owner, name: $name) {
    defaultBranchRef { name }
    pullRequests(states: MERGED, first: 100, after: $endCursor, orderBy: {field: UPDATED_AT, direction: DESC}) {
      pageInfo { hasNextPage endCursor }
      nodes {
        number title headRefName baseRefName createdAt mergedAt
        author { __typename login }
        mergeCommit { oid }
        commits(first: 1) { nodes { commit { authoredDate } } }
        reviews(first: 20) { nodes { submittedAt author { login } } }
      }
    }
  }
}";

/// 既定の branch へ `since` より後に merge した PR と、既定でない branch へ merge して除いた数。
async fn merged_changes(
    tools: &dyn Tools,
    owner: &str,
    repo: &str,
    since: &DateTime,
) -> Result<(Vec<Change>, usize), String> {
    // -f は字のまま渡す（-F は 2048・true などを数や真偽にし、query の String! と合わない）。
    let args = vec![
        "api".to_owned(),
        "graphql".to_owned(),
        "--paginate".to_owned(),
        "-f".to_owned(),
        format!("owner={owner}"),
        "-f".to_owned(),
        format!("name={repo}"),
        "-f".to_owned(),
        format!("query={CHANGES_QUERY}"),
    ];
    let out = tools.gh(&args).await?;
    let mut changes = Vec::new();
    let mut other_branch = 0;
    for page in serde_json::Deserializer::from_str(&out).into_iter::<Value>() {
        let page = page.map_err(|e| format!("GitHub の答えを読めない: {e}"))?;
        let repository = &page["data"]["repository"];
        let default = repository["defaultBranchRef"]["name"]
            .as_str()
            .unwrap_or("main");
        for pr in repository["pullRequests"]["nodes"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let merged_at = time_of(&pr["mergedAt"]).ok_or("PR の mergedAt を読めない")?;
            if merged_at.as_nanos() <= since.as_nanos() {
                continue;
            }
            if pr["baseRefName"].as_str() != Some(default) {
                other_branch += 1;
                continue;
            }
            let Some(merge_sha) = pr["mergeCommit"]["oid"].as_str() else {
                continue;
            };
            let number = pr["number"].as_i64().ok_or("PR の番号を読めない")?;
            let change = Change::builder()
                .number(number)
                .title(pr["title"].as_str().unwrap_or_default())
                .author(pr["author"]["login"].as_str().unwrap_or("ghost"))
                .is_bot(pr["author"]["__typename"].as_str() == Some("Bot"))
                .head_ref(pr["headRefName"].as_str().unwrap_or("-"))
                .set_first_commit_at(time_of(
                    &pr["commits"]["nodes"][0]["commit"]["authoredDate"],
                ))
                .created_at(time_of(&pr["createdAt"]).ok_or("PR の createdAt を読めない")?)
                .set_first_review_at(first_review(pr, &merged_at))
                .merged_at(merged_at)
                .merge_sha(merge_sha)
                .build()
                .map_err(|e| format!("PR #{number} を送る形にできない: {e}"))?;
            changes.push(change);
        }
    }
    changes.sort_by_key(|c| (c.merged_at().as_nanos(), c.number()));
    changes.dedup_by_key(|c| c.number());
    Ok((changes, other_branch))
}

/// 最初の review: merge より前に、書いた人でない人が出した物（無ければ空）。
fn first_review(pr: &Value, merged_at: &DateTime) -> Option<DateTime> {
    let author = pr["author"]["login"].as_str();
    pr["reviews"]["nodes"]
        .as_array()?
        .iter()
        .filter(|r| r["author"]["login"].as_str() != author)
        .filter_map(|r| time_of(&r["submittedAt"]))
        .filter(|t| t.as_nanos() <= merged_at.as_nanos())
        .min_by_key(DateTime::as_nanos)
}

/// release（下書きでも pre-release でもない物）と、tag の commit（手元の git で引く）。引けない tag の数も返す。
async fn releases(
    tools: &dyn Tools,
    git: &Path,
    owner: &str,
    repo: &str,
) -> Result<(Vec<Release>, usize), String> {
    let args = vec![
        "api".to_owned(),
        "--paginate".to_owned(),
        format!("repos/{owner}/{repo}/releases?per_page=100"),
    ];
    let out = tools.gh(&args).await?;
    let mut releases = Vec::new();
    let mut unreadable = 0;
    for page in serde_json::Deserializer::from_str(&out).into_iter::<Value>() {
        let page = page.map_err(|e| format!("GitHub の答えを読めない: {e}"))?;
        for r in page.as_array().into_iter().flatten() {
            if r["draft"].as_bool() == Some(true) || r["prerelease"].as_bool() == Some(true) {
                continue;
            }
            let (Some(tag), Some(published)) =
                (r["tag_name"].as_str(), time_of(&r["published_at"]))
            else {
                continue;
            };
            let args = strings(&["rev-list", "-n", "1", tag]);
            let sha = match tools.git(Some(git), &args).await {
                Ok(out) => out.trim().to_owned(),
                Err(_) => String::new(),
            };
            let Some(release) = (sha.len() == 40)
                .then(|| {
                    Release::builder()
                        .tag(tag)
                        .sha(&sha)
                        .published_at(published)
                        .build()
                        .ok()
                })
                .flatten()
                .filter(|_| tag.len() <= 255)
            else {
                unreadable += 1;
                continue;
            };
            releases.push(release);
        }
    }
    Ok((releases, unreadable))
}

/// デプロイを送った結果。
enum Sent {
    Ok,
    /// 同じ id で前と中身が違う（409。tag の付け替えなど）。飛ばして続ける。
    Conflict,
}

async fn put_deployment(
    client: &Client,
    id: &str,
    repo: &str,
    version: Option<&str>,
    sha: &str,
    started_at: &DateTime,
    source: &str,
) -> Result<Sent, String> {
    let sent = client
        .put_deployment()
        .id(id)
        .repo(repo)
        .set_version(version.map(str::to_owned))
        .sha(sha)
        .started_at(*started_at)
        .source(source)
        .send()
        .await;
    match sent {
        Ok(_) => Ok(Sent::Ok),
        Err(e) if e.as_service_error().is_some_and(|s| s.is_conflict()) => Ok(Sent::Conflict),
        Err(e) => Err(sdk(&format!("デプロイ {id} を送る"), e).0),
    }
}

/// デプロイを動き始めた順に並べ、前に動いた commit と違えば、その間の commit を送る。
/// 並べた最初のデプロイは、merge なら初めの親から（`sha^1..sha`）、バージョンのあるデプロイなら前のバージョンの release の tag から結ぶ。
async fn deployment_commits(
    client: &Client,
    tools: &dyn Tools,
    git: &Path,
    repo: &str,
    deploy_from: &str,
    releases: &[Release],
    tally: &mut Tally,
) -> Result<(), String> {
    let tag_sha: HashMap<String, String> = releases
        .iter()
        .map(|r| (canonical(r.tag()), r.sha().to_owned()))
        .collect();
    let mut by_version: Vec<(Version, &str)> = releases
        .iter()
        .filter_map(|r| Some((Version::parse(r.tag())?, r.sha())))
        .collect();
    by_version.sort_by(|a, b| a.0.cmp(&b.0));

    let mut deployments = Vec::new();
    let mut next: Option<String> = None;
    loop {
        let out = client
            .list_deployments()
            .repo(repo)
            .max_results(1000)
            .set_next_token(next.clone())
            .send()
            .await
            .map_err(|e| sdk("デプロイの一覧", e).0)?;
        deployments.extend(out.deployments().iter().cloned());
        match out.next_token() {
            Some(t) => next = Some(t.to_owned()),
            None => break,
        }
    }
    let (digest_tags, unread) = digest_tags(tools, &deployments).await;
    tally.packages_unread += unread;
    // 読んだバージョンを server に残す（数・推し量り・候補が、digest だけのデプロイをそのバージョンで見る）。
    let mut found: Vec<(String, String)> = deployments
        .iter()
        .filter(|d| d.version().is_none())
        .filter_map(|d| {
            let digest = d.digest()?;
            Some((digest.to_owned(), digest_tags.get(digest)?.clone()))
        })
        .collect();
    found.sort();
    found.dedup();
    if !found.is_empty() {
        let (owner, name) = repo
            .split_once('/')
            .ok_or("repo の名が owner/name でない")?;
        let versions = found
            .iter()
            .map(|(digest, version)| {
                four_keys_client::types::ImageVersion::builder()
                    .digest(digest)
                    .version(version)
                    .build()
                    .map_err(|e| e.to_string())
            })
            .collect::<Result<Vec<_>, String>>()?;
        for batch in versions.chunks(BATCH) {
            client
                .put_image_versions()
                .owner(owner)
                .name(name)
                .set_versions(Some(batch.to_vec()))
                .send()
                .await
                .map_err(|e| sdk("image のバージョンを送る", e).0)?;
        }
    }
    let mut prev: Option<String> = None;
    for d in &deployments {
        // digest だけで起こしたデプロイは、ghcr の packages の記録の tag をバージョンとする。
        let version = d
            .version()
            .map(str::to_owned)
            .or_else(|| d.digest().and_then(|g| digest_tags.get(g).cloned()));
        let sha = d.sha().map(str::to_owned).or_else(|| {
            version
                .as_deref()
                .and_then(|v| tag_sha.get(&canonical(v)).cloned())
        });
        let Some(sha) = sha else {
            tally.no_sha += 1;
            continue;
        };
        let base = match &prev {
            Some(before) if before == &sha => {
                continue;
            }
            Some(before) => Some(before.clone()),
            // 並べた最初のデプロイ。
            None if deploy_from == "merge" => Some(format!("{sha}^1")),
            None => version.as_deref().and_then(Version::parse).and_then(|v| {
                by_version
                    .iter()
                    .rev()
                    .find(|(w, _)| *w < v)
                    .map(|(_, s)| (*s).to_owned())
            }),
        };
        prev = Some(sha.clone());
        let Some(base) = base else {
            tally.unlinked += 1;
            continue;
        };
        let args = vec!["rev-list".to_owned(), format!("{base}..{sha}")];
        let Ok(out) = tools.git(Some(git), &args).await else {
            tally.unlinked += 1;
            continue;
        };
        let shas: Vec<String> = out.lines().map(str::to_owned).collect();
        for batch in shas.chunks(5000) {
            client
                .put_deployment_commits()
                .id(d.id())
                .set_shas(Some(batch.to_vec()))
                .send()
                .await
                .map_err(|e| sdk("デプロイの commit を送る", e).0)?;
        }
        tally.linked += 1;
    }
    Ok(())
}

/// バージョンも sha も無い、digest で起こしたデプロイの digest を、ghcr の packages の記録のバージョンの tag に読み替える表。
/// gh の token に `read:packages` が要る。読めない package（scope が無い・package が無い）は飛ばし、そのデプロイはバージョンの無いまま。
/// 返すのは表と、読めなかった package の数。
async fn digest_tags(
    tools: &dyn Tools,
    deployments: &[Deployment],
) -> (HashMap<String, String>, usize) {
    let mut packages: Vec<(String, String)> = deployments
        .iter()
        .filter(|d| d.version().is_none() && d.sha().is_none())
        .filter_map(|d| ImageRef::parse(d.image_ref()?))
        .filter(|i| i.digest.is_some())
        .filter_map(|i| {
            let (owner, package) = i.name.strip_prefix("ghcr.io/")?.split_once('/')?;
            Some((owner.to_owned(), package.to_owned()))
        })
        .collect();
    packages.sort();
    packages.dedup();
    let mut tags = HashMap::new();
    let mut unread = 0;
    for (owner, package) in packages {
        let mut read = false;
        let package = package.replace('/', "%2F");
        // 人の package と組織の package で道が違う。先に人を引き、無ければ組織を引く。
        for scope in ["users", "orgs"] {
            let args = vec![
                "api".to_owned(),
                "--paginate".to_owned(),
                format!("/{scope}/{owner}/packages/container/{package}/versions"),
                "--jq".to_owned(),
                r#".[] | "\(.name) \(.metadata.container.tags | join(","))""#.to_owned(),
            ];
            let Ok(out) = tools.gh(&args).await else {
                continue;
            };
            for line in out.lines() {
                let Some((digest, list)) = line.split_once(' ') else {
                    continue;
                };
                // バージョンと読める tag（`v1.2.3`）だけ。latest などは使わない。
                if let Some(tag) = list.split(',').find(|t| Version::parse(t).is_some()) {
                    tags.insert(digest.to_owned(), tag.to_owned());
                }
            }
            read = true;
            break;
        }
        if !read {
            unread += 1;
        }
    }
    (tags, unread)
}

#[allow(clippy::too_many_arguments)]
async fn record(
    client: &Client,
    owner: &str,
    repo: &str,
    kind: &str,
    cursor: Option<String>,
    started: &DateTime,
    now: OffsetDateTime,
    summary: &str,
) -> Result<(), String> {
    // 終わりの時は、手元の今（試験は固めた今）より前にならない。
    let finished = to_dt(OffsetDateTime::now_utc().max(now))?;
    client
        .put_sync_run()
        .owner(owner)
        .name(repo)
        .kind(kind)
        .set_cursor(cursor)
        .started_at(*started)
        .finished_at(finished)
        .summary(summary)
        .send()
        .await
        .map_err(|e| sdk("取り込みの回を記す", e).0)?;
    Ok(())
}

/// バージョンの字を、頭の v を付けた形にそろえる（読めないバージョンはそのまま）。
fn canonical(v: &str) -> String {
    Version::parse(v).map_or_else(|| v.to_owned(), |p| format!("v{p}"))
}

fn time_of(v: &Value) -> Option<DateTime> {
    let t = OffsetDateTime::parse(v.as_str()?, &Rfc3339).ok()?;
    DateTime::from_nanos(t.unix_timestamp_nanos()).ok()
}

fn to_dt(t: OffsetDateTime) -> Result<DateTime, String> {
    DateTime::from_nanos(t.unix_timestamp_nanos()).map_err(|_| "時刻が扱える幅の外".to_owned())
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| (*s).to_owned()).collect()
}
