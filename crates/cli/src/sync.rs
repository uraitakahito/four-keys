//! 取り込み（`four-keys sync`・`four-keys init --since`）。GitHub は手元の `gh api`（`gh` の token）で、git の履歴は
//! repo ごとの bare clone で読み、server に送る（server は秘密を持たない。plan-2 の段 5・confirm-6 の A）。
//!
//! repo ごとに:
//! 1. bare clone を作るか取り直す（`<git の置き場>/<owner>/<name>.git`）。
//! 2. merge した変更（既定の branch へ merge した PR）を、前の回の印（merge の時）より後から取って送る。
//! 3. release（下書きでも pre-release でもない物）を取り、tag の commit を手元の git で引いて送る。
//! 4. deploy_from が merge なら merge を、release なら release をデプロイとして送る（container は roster と CLI が送る）。
//! 5. デプロイを動き始めた順に並べ、前に動いた版と違う commit の間の commit を、手元の git で出して送る。
//! 6. 種類ごとに、取り込みの回を記す。
use std::collections::HashMap;
use std::fmt::Write as _;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use aws_smithy_types::DateTime;
use four_keys_client::Client;
use four_keys_client::types::{Change, Release};
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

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
    command.args(args).kill_on_drop(true);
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

    // 2. merge した変更。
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
    let since = options
        .since
        .or(cursor)
        .ok_or("前の回が無い。初めは four-keys init --since <日> で取る")?;
    let changes = merged_changes(tools, owner, repo, &since).await?;
    let mut added = 0;
    for batch in changes.chunks(BATCH) {
        let out = client
            .put_changes()
            .owner(owner)
            .name(repo)
            .set_changes(Some(batch.to_vec()))
            .send()
            .await
            .map_err(|e| sdk("変更を送る", e).0)?;
        added += out.added();
    }
    let newest = changes
        .iter()
        .map(Change::merged_at)
        .max()
        .copied()
        .unwrap_or(since);
    record(
        client,
        owner,
        repo,
        "changes",
        Some(newest.to_string()),
        &started,
        now,
        &format!("{} 件（新しく {added}）", changes.len()),
    )
    .await?;

    // 3. release。
    let releases = releases(tools, &git, owner, repo).await?;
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

    // 4. merge・release をデプロイとして送る。
    let mut deployed = 0;
    match deploy_from {
        "merge" => {
            for c in &changes {
                let id = format!("merge:{owner}.{repo}:{}", c.number());
                put_deployment(
                    client,
                    &id,
                    name,
                    None,
                    c.merge_sha(),
                    c.merged_at(),
                    "merge",
                )
                .await?;
                deployed += 1;
            }
        }
        "release" => {
            for r in &releases {
                let id = format!("release:{owner}.{repo}:{}", r.tag());
                put_deployment(
                    client,
                    &id,
                    name,
                    Some(r.tag()),
                    r.sha(),
                    r.published_at(),
                    "release",
                )
                .await?;
                deployed += 1;
            }
        }
        _ => {}
    }

    // 5. デプロイの間の commit。
    let tag_sha: HashMap<String, String> = releases
        .iter()
        .map(|r| (canonical(r.tag()), r.sha().to_owned()))
        .collect();
    let (linked, skipped) = deployment_commits(client, tools, &git, name, &tag_sha).await?;
    record(
        client,
        owner,
        repo,
        "commits",
        None,
        &started,
        now,
        &format!("デプロイ {linked} つに commit を結んだ（sha の読めない物 {skipped}）"),
    )
    .await?;

    Ok(format!(
        "変更 {} 件（新しく {added}）・release {} 件・デプロイとして送った {deployed} 件・commit を結んだデプロイ {linked}（sha の読めない物 {skipped}）",
        changes.len(),
        releases.len()
    ))
}

/// bare clone を作るか、取り直す。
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
            "--tags",
            "origin",
            "+refs/heads/*:refs/heads/*",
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
        reviews(first: 1) { nodes { submittedAt } }
      }
    }
  }
}";

/// 既定の branch へ `since` より後に merge した PR。
async fn merged_changes(
    tools: &dyn Tools,
    owner: &str,
    repo: &str,
    since: &DateTime,
) -> Result<Vec<Change>, String> {
    let args = vec![
        "api".to_owned(),
        "graphql".to_owned(),
        "--paginate".to_owned(),
        "-F".to_owned(),
        format!("owner={owner}"),
        "-F".to_owned(),
        format!("name={repo}"),
        "-f".to_owned(),
        format!("query={CHANGES_QUERY}"),
    ];
    let out = tools.gh(&args).await?;
    let mut changes = Vec::new();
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
            if pr["baseRefName"].as_str() != Some(default) {
                continue;
            }
            let merged_at = time_of(&pr["mergedAt"]).ok_or("PR の mergedAt を読めない")?;
            if merged_at.as_nanos() <= since.as_nanos() {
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
                .set_first_review_at(time_of(&pr["reviews"]["nodes"][0]["submittedAt"]))
                .merged_at(merged_at)
                .merge_sha(merge_sha)
                .build()
                .map_err(|e| format!("PR #{number} を送る形にできない: {e}"))?;
            changes.push(change);
        }
    }
    changes.sort_by_key(|c| (c.merged_at().as_nanos(), c.number()));
    changes.dedup_by_key(|c| c.number());
    Ok(changes)
}

/// release（下書きでも pre-release でもない物）と、tag の commit（手元の git で引く）。
async fn releases(
    tools: &dyn Tools,
    git: &Path,
    owner: &str,
    repo: &str,
) -> Result<Vec<Release>, String> {
    let args = vec![
        "api".to_owned(),
        "--paginate".to_owned(),
        format!("repos/{owner}/{repo}/releases?per_page=100"),
    ];
    let out = tools.gh(&args).await?;
    let mut releases = Vec::new();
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
            let sha = tools.git(Some(git), &args).await?.trim().to_owned();
            let release = Release::builder()
                .tag(tag)
                .sha(sha)
                .published_at(published)
                .build()
                .map_err(|e| format!("release {tag} を送る形にできない: {e}"))?;
            releases.push(release);
        }
    }
    Ok(releases)
}

async fn put_deployment(
    client: &Client,
    id: &str,
    repo: &str,
    version: Option<&str>,
    sha: &str,
    started_at: &DateTime,
    source: &str,
) -> Result<(), String> {
    client
        .put_deployment()
        .id(id)
        .repo(repo)
        .set_version(version.map(str::to_owned))
        .sha(sha)
        .started_at(*started_at)
        .source(source)
        .send()
        .await
        .map_err(|e| sdk(&format!("デプロイ {id} を送る"), e).0)?;
    Ok(())
}

/// デプロイを動き始めた順に並べ、前に動いた commit と違えば、その間の commit を送る。結んだ数と、sha の読めない数。
async fn deployment_commits(
    client: &Client,
    tools: &dyn Tools,
    git: &Path,
    repo: &str,
    tag_sha: &HashMap<String, String>,
) -> Result<(usize, usize), String> {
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
    let mut prev: Option<String> = None;
    let (mut linked, mut skipped) = (0, 0);
    for d in &deployments {
        let sha = d.sha().map(str::to_owned).or_else(|| {
            d.version()
                .and_then(|v| tag_sha.get(&canonical(v)).cloned())
        });
        let Some(sha) = sha else {
            skipped += 1;
            continue;
        };
        if let Some(before) = &prev
            && before != &sha
        {
            let args = vec!["rev-list".to_owned(), format!("{before}..{sha}")];
            let shas: Vec<String> = tools
                .git(Some(git), &args)
                .await?
                .lines()
                .map(str::to_owned)
                .collect();
            for batch in shas.chunks(5000) {
                client
                    .put_deployment_commits()
                    .id(d.id())
                    .set_shas(Some(batch.to_vec()))
                    .send()
                    .await
                    .map_err(|e| sdk("デプロイの commit を送る", e).0)?;
            }
            linked += 1;
        }
        prev = Some(sha);
    }
    Ok((linked, skipped))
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

/// 版の字を、頭の v を付けた形にそろえる（読めない版はそのまま）。
fn canonical(v: &str) -> String {
    four_keys_core::version::Version::parse(v).map_or_else(|| v.to_owned(), |p| format!("v{p}"))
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
