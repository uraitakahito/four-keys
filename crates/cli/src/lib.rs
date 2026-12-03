//! four-keys の CLI（`four-keys`）。server の API を呼ぶ。
//!
//! - server の URL は `FOUR_KEYS_URL`（既定 `http://127.0.0.1:8807`）か `--url`。
//! - repo は `owner/name` か、名の最後の部分（`pagetray`）。最後の部分は、足した repo の中で 1 つに決まる時だけ使える。
//! - 時刻（`--at`）は RFC 3339（`2026-12-04T12:40:00Z`）か、手元の時差で読む `2026-12-04 21:40`（秒は書いてもよい）。
use std::fmt::Write as _;
use std::time::Duration;

use aws_smithy_types::DateTime;
use clap::{Parser, Subcommand, ValueEnum};
use four_keys_client::config::retry::RetryConfig;
use four_keys_client::config::timeout::TimeoutConfig;
use four_keys_client::config::{BehaviorVersion, SharedHttpClient};
use four_keys_client::error::DisplayErrorContext;
use four_keys_client::types::{Deployment, Incident, Repo};
use four_keys_client::{Client, Config};
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, PrimitiveDateTime, UtcOffset};

/// 1 つの頼みにかけてよい長さ。
const TIMEOUT: Duration = Duration::from_secs(10);

/// 既定の server の URL。
pub const DEFAULT_URL: &str = "http://127.0.0.1:8807";

#[derive(Parser, Debug)]
#[command(
    name = "four-keys",
    about = "開発の Four Keys を数える server の CLI",
    version
)]
pub struct Cli {
    /// server の URL（既定は環境変数 FOUR_KEYS_URL、無ければ http://127.0.0.1:8807）。
    #[arg(long, global = true)]
    pub url: Option<String>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// 測る repo を足す・替える・並べる。
    #[command(subcommand)]
    Repo(RepoCommand),
    /// デプロイを記す（手で起こした container の版など。roster の起こし直しは roster が送る）。
    Deploy {
        /// repo（`owner/name` か名の最後の部分）。
        repo: String,
        /// 動き始めた版（`v2.2.2`）。digest だけで起こした時は `--digest` を書く。
        version: Option<String>,
        /// image の digest（`sha256:…`）。
        #[arg(long)]
        digest: Option<String>,
        /// 動き始めた時（既定は今）。
        #[arg(long)]
        at: Option<String>,
    },
    /// 障害を記す。打つ順: 気づいたら open → 直した版を起こす → 動いたのを見て close。
    #[command(subcommand)]
    Incident(IncidentCommand),
}

#[derive(Subcommand, Debug)]
pub enum RepoCommand {
    /// repo を足す（同じ名なら中身を替える）。
    Add {
        /// `owner/name`。
        name: String,
        /// 何をデプロイと数えるか。
        #[arg(long = "deploy", value_enum)]
        deploy_from: DeployFrom,
        /// container の image の名（`ghcr.io/<owner>/<名>`。--deploy container の時に要る）。
        #[arg(long)]
        image: Option<String>,
        /// 前の image の名（何度でも）。
        #[arg(long = "alias")]
        aliases: Vec<String>,
        /// 記し始めた時。これより前の直しの版は、推し量りで障害とする。
        #[arg(long)]
        recording_since: Option<String>,
    },
    /// repo を並べる。
    List {
        /// JSON で出す。
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum IncidentCommand {
    /// 障害を開く。
    Open {
        /// repo（`owner/name` か名の最後の部分）。
        repo: String,
        /// 何が起きたか（短く）。
        title: String,
        /// 始まり（既定は今）。
        #[arg(long)]
        at: Option<String>,
        /// 壊した版（書かなければ、始まりより前に最後に動き始めた版と見立てる）。
        #[arg(long)]
        version: Option<String>,
    },
    /// 障害を閉じる（直した版が動いたのを見てから）。
    Close {
        /// 障害の番号。
        number: i64,
        /// 閉じた時（既定は今）。
        #[arg(long)]
        at: Option<String>,
        /// 直した版（書けば、その版が動き始めた時が終わり。書かなければ閉じた時）。
        #[arg(long)]
        version: Option<String>,
    },
    /// 障害を並べる。
    List {
        /// repo で絞る。
        #[arg(long)]
        repo: Option<String>,
        /// 開いている物だけ。
        #[arg(long)]
        open: bool,
        /// JSON で出す。
        #[arg(long)]
        json: bool,
    },
}

#[derive(ValueEnum, Clone, Copy, Debug)]
pub enum DeployFrom {
    /// 手元で動き始めた時（roster か four-keys deploy が送る）。
    Container,
    /// release の公開。
    Release,
    /// main への merge。
    Merge,
}

impl DeployFrom {
    fn as_str(self) -> &'static str {
        match self {
            DeployFrom::Container => "container",
            DeployFrom::Release => "release",
            DeployFrom::Merge => "merge",
        }
    }
}

/// CLI の失敗（字は人に見せる物）。
#[derive(Debug)]
pub struct Failure(pub String);

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// 呼ぶ先の誤りを、人に見せる字にする（server の訳の字があればそれ、無ければ繋がらない訳）。
fn sdk<E>(
    what: &str,
    e: four_keys_client::error::SdkError<E, four_keys_client::config::http::HttpResponse>,
) -> Failure
where
    E: std::error::Error + four_keys_client::error::ProvideErrorMetadata + Send + Sync + 'static,
{
    use four_keys_client::error::SdkError;
    match &e {
        SdkError::ServiceError(service) => {
            let err = service.err();
            let message = err.message().unwrap_or("訳の無い誤り");
            let code = err.code().unwrap_or("Error");
            Failure(format!("{what}: {message}（{code}）"))
        }
        SdkError::DispatchFailure(_) | SdkError::TimeoutError(_) => Failure(format!(
            "{what}: server に繋がらない（FOUR_KEYS_URL・--url を見る。起きているか: curl <URL>/healthz）: {}",
            DisplayErrorContext(&e)
        )),
        _ => Failure(format!("{what}: {}", DisplayErrorContext(&e))),
    }
}

/// server の client。
pub fn client(url: &str) -> Client {
    let http: SharedHttpClient = aws_smithy_http_client::Builder::new()
        .pool_max_idle_per_host(0)
        .build_http();
    let config = Config::builder()
        .behavior_version(BehaviorVersion::latest())
        .endpoint_url(url)
        .http_client(http)
        // 送り直さない（PutDeployment は id、OpenIncident は送り直しの印で 1 件になるが、人が打ち直す方が分かりやすい）。
        .retry_config(RetryConfig::disabled())
        .timeout_config(TimeoutConfig::builder().operation_timeout(TIMEOUT).build())
        .build();
    Client::from_conf(config)
}

/// 手元の時差（main の初め、糸が 1 本の内に読む。読めなければ UTC）。
pub fn local_offset() -> UtcOffset {
    UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC)
}

/// 打った命令を流し、人に見せる字を返す。`now` は「今」（試験は固める）、`offset` は手元の時差。
pub async fn run(cli: Cli, now: OffsetDateTime, offset: UtcOffset) -> Result<String, Failure> {
    let url = cli
        .url
        .or_else(|| std::env::var("FOUR_KEYS_URL").ok())
        .unwrap_or_else(|| DEFAULT_URL.to_owned());
    let client = client(&url);
    match cli.command {
        Command::Repo(RepoCommand::Add {
            name,
            deploy_from,
            image,
            aliases,
            recording_since,
        }) => {
            let (owner, repo) = name
                .split_once('/')
                .ok_or_else(|| Failure(format!("repo は owner/name の形で書く: {name}")))?;
            let since = recording_since.map(|s| at(&s, offset)).transpose()?;
            let out = client
                .put_repo()
                .owner(owner)
                .name(repo)
                .deploy_from(deploy_from.as_str())
                .set_image(image)
                .set_image_aliases((!aliases.is_empty()).then_some(aliases))
                .set_recording_since(since)
                .send()
                .await
                .map_err(|e| sdk("repo add", e))?;
            let repo = out.repo();
            Ok(format!("足した: {}\n", repo_line(repo)))
        }
        Command::Repo(RepoCommand::List { json }) => {
            let out = client
                .list_repos()
                .send()
                .await
                .map_err(|e| sdk("repo list", e))?;
            if json {
                return Ok(format!("{}\n", repos_json(out.repos())));
            }
            let mut s = String::new();
            for r in out.repos() {
                let _ = writeln!(s, "{}", repo_line(r));
            }
            if s.is_empty() {
                s.push_str("repo は無い（four-keys repo add で足す）\n");
            }
            Ok(s)
        }
        Command::Deploy {
            repo,
            version,
            digest,
            at: started,
        } => {
            let repo = resolve(&client, &repo).await?;
            if version.is_none() && digest.is_none() {
                return Err(Failure("版か --digest のどちらかを書く".to_owned()));
            }
            let started_at = match started {
                Some(s) => at(&s, offset)?,
                None => to_datetime(now)?,
            };
            let stamp = stamp(&started_at)?;
            // id は repo・版か digest・動き始めた時から作る（同じ命令を打ち直しても 1 件）。
            let key = version
                .clone()
                .or_else(|| digest.clone())
                .unwrap_or_default();
            let id = format!(
                "cli:{}:{}:{}",
                repo.replace('/', "."),
                key.replace("sha256:", ""),
                stamp
            );
            let id: String = id.chars().take(128).collect();
            let out = client
                .put_deployment()
                .id(&id)
                .repo(&repo)
                .set_version(version)
                .set_digest(digest)
                .started_at(started_at)
                .source("cli")
                .send()
                .await
                .map_err(|e| sdk("deploy", e))?;
            let d = out.deployment();
            let verb = if out.created() {
                "記した"
            } else {
                "もう記してある"
            };
            Ok(format!(
                "{verb}: {}（{} に動き始めた）\n",
                deployment_label(d),
                show(d.started_at(), offset)
            ))
        }
        Command::Incident(IncidentCommand::Open {
            repo,
            title,
            at: started,
            version,
        }) => {
            let repo = resolve(&client, &repo).await?;
            // 書かなければ、打った手元の今（server の時計でなく）。
            let started_at = match started {
                Some(s) => at(&s, offset)?,
                None => to_datetime(now)?,
            };
            let out = client
                .open_incident()
                .repo(&repo)
                .title(title)
                .started_at(started_at)
                .set_version(version)
                .client_token(token(now))
                .send()
                .await
                .map_err(|e| sdk("incident open", e))?;
            let i = out.incident();
            let caused = i
                .caused_by()
                .map_or_else(|| "（前のデプロイが無い）".to_owned(), deployment_label);
            Ok(format!(
                "開いた: 障害 {}（{}・壊した版の見立て {}・始まり {}）\n直した版が動いたのを見てから: four-keys incident close {} --version <直した版>\n",
                i.number(),
                i.repo(),
                caused,
                show(i.started_at(), offset),
                i.number()
            ))
        }
        Command::Incident(IncidentCommand::Close {
            number,
            at: closed,
            version,
        }) => {
            let closed_at = match closed {
                Some(s) => at(&s, offset)?,
                None => to_datetime(now)?,
            };
            let out = client
                .close_incident()
                .number(number)
                .closed_at(closed_at)
                .set_version(version)
                .send()
                .await
                .map_err(|e| sdk("incident close", e))?;
            let i = out.incident();
            let end = i
                .ended_at()
                .map_or_else(|| "-".to_owned(), |t| show(t, offset));
            let how = match i.fixed_version() {
                Some(v) if i.ended_at() != i.closed_at() => format!("{v} が動き始めた時"),
                Some(v) => format!(
                    "{v} のデプロイがまだ無いので、閉じた時。後で {v} が動き始めれば、終わりはその時に替わる"
                ),
                None => "閉じた時".to_owned(),
            };
            Ok(format!(
                "閉じた: 障害 {}（終わり = {how}・{end}）\n",
                i.number()
            ))
        }
        Command::Incident(IncidentCommand::List { repo, open, json }) => {
            let repo = match repo {
                Some(r) => Some(resolve(&client, &r).await?),
                None => None,
            };
            let out = client
                .list_incidents()
                .set_repo(repo)
                .set_open(open.then_some(true))
                .send()
                .await
                .map_err(|e| sdk("incident list", e))?;
            if json {
                return Ok(format!("{}\n", incidents_json(out.incidents())));
            }
            let mut s = String::new();
            for i in out.incidents() {
                let state = match i.ended_at() {
                    Some(end) => format!("閉じた（終わり {}）", show(end, offset)),
                    None => "開いている".to_owned(),
                };
                let caused = i
                    .caused_by()
                    .map_or_else(|| "-".to_owned(), deployment_label);
                let _ = writeln!(
                    s,
                    "{:>4}  {}  {}  始まり {}  壊した版 {}  {}",
                    i.number(),
                    i.repo(),
                    i.title(),
                    show(i.started_at(), offset),
                    caused,
                    state
                );
            }
            if s.is_empty() {
                s.push_str("障害は無い\n");
            }
            Ok(s)
        }
    }
}

/// repo の名を `owner/name` にする。名の最後の部分だけなら、足した repo の中で 1 つに決まる時だけ。
async fn resolve(client: &Client, name: &str) -> Result<String, Failure> {
    if name.contains('/') {
        return Ok(name.to_owned());
    }
    let out = client
        .list_repos()
        .send()
        .await
        .map_err(|e| sdk("repo の名を引く", e))?;
    let hits: Vec<&str> = out
        .repos()
        .iter()
        .map(|r| r.name())
        .filter(|n| n.rsplit('/').next() == Some(name))
        .collect();
    match hits.as_slice() {
        [one] => Ok((*one).to_owned()),
        [] => Err(Failure(format!(
            "repo {name} は無い（four-keys repo list で見る）"
        ))),
        many => Err(Failure(format!(
            "repo {name} が 1 つに決まらない（{}）。owner/name で書く",
            many.join("・")
        ))),
    }
}

/// `--at` の字を時刻にする: RFC 3339 か、手元の時差で読む `YYYY-MM-DD HH:MM[:SS]`。
pub fn at(s: &str, offset: UtcOffset) -> Result<DateTime, Failure> {
    let t = OffsetDateTime::parse(s, &Rfc3339).or_else(|_| local(s, offset));
    to_datetime(t.map_err(|()| {
        Failure(format!(
            "時刻を読めない（2026-12-04T12:40:00Z か 2026-12-04 21:40 の形）: {s}"
        ))
    })?)
}

fn local(s: &str, offset: UtcOffset) -> Result<OffsetDateTime, ()> {
    let (date, clock) = s.trim().split_once(' ').ok_or(())?;
    let mut d = date.split('-').map(str::parse::<u32>);
    let (Some(Ok(y)), Some(Ok(m)), Some(Ok(day)), None) = (d.next(), d.next(), d.next(), d.next())
    else {
        return Err(());
    };
    let mut c = clock.split(':').map(str::parse::<u8>);
    let (Some(Ok(h)), Some(Ok(min))) = (c.next(), c.next()) else {
        return Err(());
    };
    let sec = match c.next() {
        None => 0,
        Some(Ok(sec)) => sec,
        Some(Err(_)) => return Err(()),
    };
    if c.next().is_some() {
        return Err(());
    }
    let month = time::Month::try_from(u8::try_from(m).map_err(|_| ())?).map_err(|_| ())?;
    let date = time::Date::from_calendar_date(
        i32::try_from(y).map_err(|_| ())?,
        month,
        u8::try_from(day).map_err(|_| ())?,
    )
    .map_err(|_| ())?;
    let clock = time::Time::from_hms(h, min, sec).map_err(|_| ())?;
    Ok(PrimitiveDateTime::new(date, clock).assume_offset(offset))
}

fn to_datetime(t: OffsetDateTime) -> Result<DateTime, Failure> {
    DateTime::from_nanos(t.unix_timestamp_nanos())
        .map_err(|_| Failure("時刻が扱える幅の外".to_owned()))
}

/// 時刻を、id に入れる字（UTC・ミリ秒まで）にする。
fn stamp(t: &DateTime) -> Result<String, Failure> {
    let t = OffsetDateTime::from_unix_timestamp_nanos(t.as_nanos())
        .map_err(|_| Failure("時刻が扱える幅の外".to_owned()))?;
    let t = t
        .replace_nanosecond(t.millisecond() as u32 * 1_000_000)
        .unwrap_or(t);
    t.format(&Rfc3339).map_err(|e| Failure(e.to_string()))
}

/// 時刻を、手元の時差で見せる（`2026-12-04 21:40:00 +09:00`）。
fn show(t: &DateTime, offset: UtcOffset) -> String {
    OffsetDateTime::from_unix_timestamp(t.secs()).map_or_else(
        |_| t.to_string(),
        |t| {
            let t = t.to_offset(offset);
            let (h, m, _) = offset.as_hms();
            format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {}{:02}:{:02}",
                t.year(),
                u8::from(t.month()),
                t.day(),
                t.hour(),
                t.minute(),
                t.second(),
                if offset.is_negative() { '-' } else { '+' },
                h.unsigned_abs(),
                m.unsigned_abs()
            )
        },
    )
}

/// 送り直しの印: 今の時刻と process の番号から作る（打つたびに違い、同じ打ちの中の送り直しでは同じ）。
fn token(now: OffsetDateTime) -> String {
    format!(
        "cli-{:x}-{:x}",
        now.unix_timestamp_nanos(),
        std::process::id()
    )
}

fn repo_line(r: &Repo) -> String {
    let mut s = format!("{}  {}", r.name(), r.deploy_from());
    if let Some(image) = r.image() {
        let _ = write!(s, "  {image}");
    }
    if !r.image_aliases().is_empty() {
        let _ = write!(s, "（前の名 {}）", r.image_aliases().join("・"));
    }
    if let Some(since) = r.recording_since() {
        let _ = write!(s, "  記し始め {since}");
    }
    s
}

fn deployment_label(d: &Deployment) -> String {
    let what = d
        .version()
        .map(str::to_owned)
        .or_else(|| {
            d.digest()
                .map(|x| x.chars().take(19).collect::<String>() + "…")
        })
        .unwrap_or_else(|| d.id().to_owned());
    format!("{} {what}", d.repo())
}

fn time_json(t: Option<&DateTime>) -> serde_json::Value {
    t.map_or(serde_json::Value::Null, |t| {
        serde_json::Value::String(t.to_string())
    })
}

fn repos_json(repos: &[Repo]) -> serde_json::Value {
    serde_json::Value::Array(
        repos
            .iter()
            .map(|r| {
                serde_json::json!({
                    "name": r.name(),
                    "deployFrom": r.deploy_from(),
                    "image": r.image(),
                    "imageAliases": r.image_aliases(),
                    "recordingSince": time_json(r.recording_since()),
                })
            })
            .collect(),
    )
}

fn incidents_json(incidents: &[Incident]) -> serde_json::Value {
    serde_json::Value::Array(
        incidents
            .iter()
            .map(|i| {
                serde_json::json!({
                    "number": i.number(),
                    "repo": i.repo(),
                    "title": i.title(),
                    "startedAt": time_json(i.started_at().into()),
                    "version": i.version(),
                    "causedBy": i.caused_by().map(|d| d.id()),
                    "closedAt": time_json(i.closed_at()),
                    "fixedVersion": i.fixed_version(),
                    "endedAt": time_json(i.ended_at()),
                })
            })
            .collect(),
    )
}
