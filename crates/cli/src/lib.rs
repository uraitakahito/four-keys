//! four-keys の CLI（`four-keys`）。server の API を呼ぶ。
//!
//! - server の URL は `FOUR_KEYS_URL`（既定 `http://127.0.0.1:8807`）か `--url`。
//! - repo は `owner/name` か、名の最後の部分（`message-records`）。最後の部分は、足した repo の中で 1 つに決まる時だけ使える。
//! - 時刻（`--at`）は RFC 3339（`2026-12-04T12:40:00Z`）か、手元の時差で読む `2026-12-04 21:40`（秒は書いてもよい）。
pub mod sync;

use std::fmt::Write as _;
use std::path::PathBuf;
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

/// 1 度の送りにかけてよい長さ。server の時間切れ（5 秒。答えは 503）より長くして、server の 503 を受けて送り直す
/// （短いと、server が 4〜5 秒かかる時に client が先に切り、server の訳の字が見えないまま 3 度とも切る）。
const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(6);
/// 1 つの命令（送り直しを含む）にかけてよい長さ。
const TIMEOUT: Duration = Duration::from_secs(20);
/// 送る回数の上限（時間切れ・503 など、送り直せば通る見込みの物だけを送り直す）。
const ATTEMPTS: u32 = 3;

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
    /// 計測対象のリポジトリを足す・替える・並べる。
    #[command(subcommand)]
    Repo(RepoCommand),
    /// デプロイを記す（手で起こした container のバージョンなど。roster の起こし直しは roster が送る）。
    Deploy {
        /// repo（`owner/name` か名の最後の部分）。
        repo: String,
        /// 動き始めたバージョン（`v2.2.2`）。digest だけで起こした時は `--digest` を書く。
        version: Option<String>,
        /// image の digest（`sha256:…`）。
        #[arg(long)]
        digest: Option<String>,
        /// 動き始めた時（既定は今）。
        #[arg(long)]
        at: Option<String>,
    },
    /// 障害を記す。打つ順: 気づいたら open → 直したバージョンを起こす → 動いたのを見て close。
    #[command(subcommand)]
    Incident(IncidentCommand),
    /// 4 つの数を、repo ごと・週ごと（ISO の週・UTC）に出す（数を見る前に four-keys sync を打つ）。
    Report {
        /// 何週ぶん（今の週を含む）。
        #[arg(long, default_value_t = 4)]
        weeks: u32,
        /// この repo だけ（owner/name か名の最後の部分）。
        #[arg(long)]
        repo: Option<String>,
        /// JSON で出す（段も含む）。
        #[arg(long)]
        json: bool,
        /// 推し量り（起こし直しの記録が無い release・記し始める前の直しのバージョン）を使わず、記した物だけで数える。
        #[arg(long, conflicts_with = "with_inferred")]
        recorded_only: bool,
        /// 推し量りの障害を、復元時間にも混ぜる。
        #[arg(long)]
        with_inferred: bool,
    },
    /// 記し忘れの候補（直しのバージョンで障害に結ばれていない・7 日を過ぎて閉じていない・バージョンの読めないデプロイ）。
    Gaps {
        /// この repo だけ（owner/name か名の最後の部分）。
        #[arg(long)]
        repo: Option<String>,
    },
    /// 間違えて記した物を取り消す（行は消さず、数・一覧・候補から除く）。
    #[command(subcommand)]
    Void(VoidCommand),
    /// 記し忘れの候補の直しのバージョンを、障害でないと記して候補から外す（デプロイと数は変えない。戻す手は無い）。
    Dismiss {
        /// repo（`owner/name` か名の最後の部分）。
        repo: String,
        /// 直しのバージョン（`four-keys gaps` に出たバージョン）。
        version: String,
        /// 障害でない訳。
        reason: String,
    },
    /// GitHub（gh の token）と手元の git から、merge した変更・release・デプロイの間の commit を取り込む（前の回の続きから）。
    Sync {
        /// この repo だけ（owner/name か名の最後の部分）。
        #[arg(long)]
        repo: Option<String>,
        /// bare clone の置き場（既定 ~/.local/share/four-keys/git）。
        #[arg(long)]
        git_dir: Option<PathBuf>,
    },
    /// 初めの取り込み: この時より後に merge した変更から取る（前の回の印を使わない）。
    Init {
        /// この時より後（2026-11-21 や RFC 3339）。
        #[arg(long)]
        since: String,
        /// この repo だけ（owner/name か名の最後の部分）。
        #[arg(long)]
        repo: Option<String>,
        /// bare clone の置き場（既定 ~/.local/share/four-keys/git）。
        #[arg(long)]
        git_dir: Option<PathBuf>,
    },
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
        /// 記し始めた時。これより前の直しのバージョンは、推し量りで障害とする。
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
pub enum VoidCommand {
    /// 障害を取り消す。
    Incident {
        /// 障害の番号。
        number: i64,
        /// 取り消す訳。
        reason: String,
    },
    /// デプロイを取り消す（id は four-keys の答えや一覧の物）。
    Deployment {
        /// デプロイの id。
        id: String,
        /// 取り消す訳。
        reason: String,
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
        /// 壊したバージョン（書かなければ、始まりより前に最後に動き始めたバージョンと見立てる）。
        #[arg(long)]
        version: Option<String>,
        /// 送り直しの印（時間切れで終わった時に出る打ち直しの命令が付ける。ふつうは書かない）。
        #[arg(long, hide = true)]
        token: Option<String>,
    },
    /// 障害を閉じる（直したバージョンが動いたのを見てから）。
    Close {
        /// 障害の番号。
        number: i64,
        /// 閉じた時（既定は、server が受けた時。打ち直しても同じ 1 件として受ける）。
        #[arg(long)]
        at: Option<String>,
        /// 直したバージョン（書けば、そのバージョンが動き始めた時が終わり。書かなければ閉じた時）。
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
pub(crate) fn sdk<E>(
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
        // 時間切れ・503 は 3 回まで送り直す。1 度の命令の中では、deploy の id と open の送り直しの印が同じなので、
        // 送り直しても 1 件（server が id と印で 1 件にする）。close も、同じ中身の 2 度目は server が 200 で返す。
        .retry_config(RetryConfig::standard().with_max_attempts(ATTEMPTS))
        .timeout_config(
            TimeoutConfig::builder()
                .operation_attempt_timeout(ATTEMPT_TIMEOUT)
                .operation_timeout(TIMEOUT)
                .build(),
        )
        .build();
    Client::from_conf(config)
}

/// 手元の時差（main の初め、糸が 1 本の内に読む。読めなければ UTC）。
pub fn local_offset() -> UtcOffset {
    UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC)
}

/// 打った命令を流し、人に見せる字を返す。`now` は「今」（試験は固める）、`offset` は手元の時差。
pub async fn run(cli: Cli, now: OffsetDateTime, offset: UtcOffset) -> Result<String, Failure> {
    run_with(cli, now, offset, &sync::Real).await
}

/// [`run`] の、外の命令（gh と git）を差し替えられる形（試験が作り物を渡す）。
pub async fn run_with(
    cli: Cli,
    now: OffsetDateTime,
    offset: UtcOffset,
    tools: &dyn sync::Tools,
) -> Result<String, Failure> {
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
                return Err(Failure("バージョンか --digest のどちらかを書く".to_owned()));
            }
            let started_at = match started {
                Some(s) => at(&s, offset)?,
                None => to_datetime(now)?,
            };
            let stamp = stamp(&started_at)?;
            // id は動き始めた時と、repo・バージョンか digest の短い hash から作る（長い repo の名でも切れない）。
            // 同じ --at で打ち直せば 1 件。--at を書かずに打ち直すと、打った時が替わるので別の 1 件になる。
            let key = version
                .clone()
                .or_else(|| digest.clone())
                .unwrap_or_default();
            let id = format!("cli:{stamp}:{:016x}", fnv(&format!("{repo}\n{key}")));
            let out = client
                .put_deployment()
                .id(&id)
                .repo(&repo)
                .set_version(version.clone())
                .set_digest(digest.clone())
                .started_at(started_at)
                .source("cli")
                .send()
                .await
                .map_err(|e| {
                    let timed_out = timed_out(&e);
                    let mut f = sdk("deploy", e);
                    if timed_out {
                        let _ = write!(
                            f.0,
                            "\n届いたかもしれない。同じ 1 件として打ち直すなら: four-keys deploy {repo} {} --at {stamp}",
                            match (&version, &digest) {
                                (Some(v), _) => v.clone(),
                                (None, Some(d)) => format!("--digest {d}"),
                                (None, None) => String::new(),
                            }
                        );
                    }
                    f
                })?;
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
            token: sent_token,
        }) => {
            let repo = resolve(&client, &repo).await?;
            // 書かなければ、打った手元の今（server の時計でなく）。
            let started_at = match started {
                Some(s) => at(&s, offset)?,
                None => to_datetime(now)?,
            };
            let token = sent_token.unwrap_or_else(|| token(now));
            let stamp = stamp(&started_at)?;
            let out = client
                .open_incident()
                .repo(&repo)
                .title(&title)
                .started_at(started_at)
                .set_version(version.clone())
                .client_token(&token)
                .send()
                .await
                .map_err(|e| {
                    let timed_out = timed_out(&e);
                    let mut f = sdk("incident open", e);
                    if timed_out {
                        let _ = write!(
                            f.0,
                            "\n届いたかもしれない。先に four-keys incident list --repo {repo} --open を見る。\n同じ 1 件として打ち直すなら: four-keys incident open {repo} {} --at {stamp} --token {token}{}",
                            shell_quote(&title),
                            version.map(|v| format!(" --version {v}")).unwrap_or_default()
                        );
                    }
                    f
                })?;
            let i = out.incident();
            let caused = i
                .caused_by()
                .map_or_else(|| "（前のデプロイが無い）".to_owned(), deployment_label);
            Ok(format!(
                "開いた: 障害 {}（{}・壊したバージョンの見立て {}・始まり {}）\n直したバージョンが動いたのを見てから: four-keys incident close {} --version <直したバージョン>\n",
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
            // --at を書かなければ送らない（server が受けた時で閉じ、打ち直しは同じ 1 件として 200 で返る）。
            let closed_at = closed.map(|s| at(&s, offset)).transpose()?;
            let out = client
                .close_incident()
                .number(number)
                .set_closed_at(closed_at)
                .set_version(version)
                .send()
                .await
                .map_err(|e| sdk("incident close", e))?;
            let i = out.incident();
            let end = i
                .ended_at()
                .map_or_else(|| "-".to_owned(), |t| show(t, offset));
            let how = match i.fixed_version() {
                Some(v) if fixed_deployed(&client, i).await? => format!("{v} が動き始めた時"),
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
        Command::Report {
            weeks,
            repo,
            json,
            recorded_only,
            with_inferred,
        } => {
            if !(1..=520).contains(&weeks) {
                return Err(Failure("--weeks は 1 から 520 まで".to_owned()));
            }
            let repo = match repo {
                Some(r) => Some(resolve(&client, &r).await?),
                None => None,
            };
            // 窓: 今の週の終わり（次の月曜 0 時・UTC）から、weeks 週前まで。
            let today = now.to_offset(UtcOffset::UTC).date();
            let next_monday = today
                + time::Duration::days(7 - i64::from(today.weekday().number_days_from_monday()));
            let to = next_monday.midnight().assume_utc();
            let from = to - time::Duration::weeks(i64::from(weeks));
            let out = client
                .get_metrics()
                .set_repo(repo)
                .from(to_datetime(from)?)
                .to(to_datetime(to)?)
                .set_recorded_only(recorded_only.then_some(true))
                .set_with_inferred(with_inferred.then_some(true))
                .send()
                .await
                .map_err(|e| sdk("report", e))?;
            if json {
                return Ok(format!("{}\n", report_json(&out)));
            }
            Ok(report_table(&out))
        }
        Command::Gaps { repo } => {
            let repo = match repo {
                Some(r) => Some(resolve(&client, &r).await?),
                None => None,
            };
            let out = client
                .list_gaps()
                .set_repo(repo)
                .send()
                .await
                .map_err(|e| sdk("gaps", e))?;
            let mut s = String::new();
            for g in out.gaps() {
                let short = g.repo().rsplit('/').next().unwrap_or(g.repo());
                let at = show(g.at(), offset);
                match g.kind() {
                    "fix-without-incident" => {
                        let fix = g.what().unwrap_or("-");
                        let _ = writeln!(
                            s,
                            "{}  {fix}  直しのバージョンだが、記した障害に結ばれていない（{at} に動き始めた）",
                            g.repo()
                        );
                        match g.previous_version() {
                            Some(prev) => {
                                let _ = writeln!(
                                    s,
                                    "    → 障害だったら four-keys incident open {short} '<何が起きたか>' --version {prev} --at '<始まり>' のあと close --version {fix}"
                                );
                            }
                            None => {
                                let _ = writeln!(
                                    s,
                                    "    → 障害だったら four-keys incident open {short} '<何が起きたか>' --at '<始まり>' のあと close --version {fix}"
                                );
                            }
                        }
                        let _ = writeln!(
                            s,
                            "    → 障害でなければ four-keys dismiss {short} {fix} '<訳>'"
                        );
                    }
                    "open-too-long" => {
                        let n = g.incident().unwrap_or_default();
                        let _ = writeln!(
                            s,
                            "{}  障害 {n}  7 日を過ぎても閉じていない（始まり {at}）",
                            g.repo()
                        );
                        let _ = writeln!(
                            s,
                            "    → four-keys incident close {n} --version <直したバージョン>"
                        );
                    }
                    "unknown-version" => {
                        let what: String = g.what().unwrap_or("-").chars().take(19).collect();
                        let _ = writeln!(
                            s,
                            "{}  {what}…  バージョンの読めないデプロイ（digest だけ。{at} に動き始めた）",
                            g.repo()
                        );
                        let _ = writeln!(
                            s,
                            "    → バージョンが分かれば four-keys deploy {short} <バージョン> --at '<同じ時刻>' で記し、このデプロイは four-keys void deployment {} '<訳>' で取り消す",
                            g.deployment_id().unwrap_or("-")
                        );
                    }
                    other => {
                        let _ = writeln!(s, "{}  {other}  {at}", g.repo());
                    }
                }
            }
            if s.is_empty() {
                s.push_str("記し忘れの候補は無い\n");
            }
            Ok(s)
        }
        Command::Void(VoidCommand::Incident { number, reason }) => {
            client
                .void_incident()
                .number(number)
                .reason(reason)
                .send()
                .await
                .map_err(|e| sdk("void incident", e))?;
            Ok(format!(
                "取り消した: 障害 {number}（数・一覧・候補から除く）\n"
            ))
        }
        Command::Void(VoidCommand::Deployment { id, reason }) => {
            client
                .void_deployment()
                .id(&id)
                .reason(reason)
                .send()
                .await
                .map_err(|e| sdk("void deployment", e))?;
            Ok(format!(
                "取り消した: デプロイ {id}（数・一覧・候補から除く）\n"
            ))
        }
        Command::Dismiss {
            repo,
            version,
            reason,
        } => {
            let repo = resolve(&client, &repo).await?;
            let (owner, name) = repo.split_once('/').unwrap_or((&repo, ""));
            client
                .dismiss_gap()
                .owner(owner)
                .name(name)
                .version(&version)
                .reason(reason)
                .send()
                .await
                .map_err(|e| sdk("dismiss", e))?;
            Ok(format!(
                "障害でないと記した: {repo} {version}（記し忘れの候補から外す。デプロイと数は変えない）\n"
            ))
        }
        Command::Sync { repo, git_dir } => {
            let repo = match repo {
                Some(r) => Some(resolve(&client, &r).await?),
                None => None,
            };
            let options = sync::Options {
                repo,
                since: None,
                git_dir: git_dir.map_or_else(sync::default_git_dir, Ok)?,
            };
            sync::sync(&client, tools, &options, now).await
        }
        Command::Init {
            since,
            repo,
            git_dir,
        } => {
            let repo = match repo {
                Some(r) => Some(resolve(&client, &r).await?),
                None => None,
            };
            // 日だけ（2026-11-21）なら、手元の時差のその日の 0 時。
            let since = if since.len() == 10 {
                at(&format!("{since} 00:00"), offset)?
            } else {
                at(&since, offset)?
            };
            let options = sync::Options {
                repo,
                since: Some(since),
                git_dir: git_dir.map_or_else(sync::default_git_dir, Ok)?,
            };
            sync::sync(&client, tools, &options, now).await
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
                    "{:>4}  {}  {}  始まり {}  壊したバージョン {}  {}",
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

/// 直したバージョンのデプロイが、障害の始まりより後に在るか（終わりの字を選ぶため。時刻の比べでなく一覧で見る）。
async fn fixed_deployed(client: &Client, i: &Incident) -> Result<bool, Failure> {
    let Some(fixed) = i.fixed_version() else {
        return Ok(false);
    };
    let out = client
        .list_deployments()
        .repo(i.repo())
        .from(*i.started_at())
        .max_results(1000)
        .send()
        .await
        .map_err(|e| sdk("直したバージョンのデプロイを見る", e))?;
    Ok(out.deployments().iter().any(|d| {
        d.version()
            .is_some_and(|v| v.trim_start_matches('v') == fixed.trim_start_matches('v'))
    }))
}

/// 時間切れで終わったか（届いたかもしれない）。
fn timed_out<E, R>(e: &four_keys_client::error::SdkError<E, R>) -> bool {
    use four_keys_client::error::SdkError;
    match e {
        SdkError::TimeoutError(_) => true,
        SdkError::DispatchFailure(d) => d.is_timeout(),
        _ => false,
    }
}

/// shell の 1 重の引用（'…'。中の ' は '\''）。打ち直しの命令を貼った時に、$・`・\ が展開されないように。
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// 短い hash（FNV-1a 64 bit）。id を長くしないため。
fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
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

/// 時間を読みやすく（2 日より短ければ時間、ほかは日）。
fn duration(hours: Option<f64>) -> String {
    match hours {
        None => "-".to_owned(),
        Some(h) if h < 48.0 => format!("{h:.1} 時間"),
        Some(h) => format!("{:.1} 日", h / 24.0),
    }
}

fn rate(n: &four_keys_client::types::Numbers) -> String {
    match n.change_failure_rate() {
        None => "-".to_owned(),
        Some(r) if n.inferred_failed_deployments() > 0 => format!(
            "{:.0}%（{}/{}・推し量り {}）",
            r * 100.0,
            n.failed_deployments(),
            n.deployments(),
            n.inferred_failed_deployments()
        ),
        Some(r) => format!(
            "{:.0}%（{}/{}）",
            r * 100.0,
            n.failed_deployments(),
            n.deployments()
        ),
    }
}

fn report_table(out: &four_keys_client::operation::get_metrics::GetMetricsOutput) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "{:<28} {:<9} {:>6}  {:<16} {:<14} 復元(中央)",
        "repo", "週", "デプロイ", "リードタイム(中央)", "変更障害率"
    );
    for r in out.repos() {
        for w in r.weeks() {
            let n = w.numbers();
            let _ = writeln!(
                s,
                "{:<28} {:<9} {:>6}  {:<16} {:<14} {}",
                r.repo(),
                w.week(),
                n.deployments(),
                duration(n.lead_time_median_hours()),
                rate(n),
                duration(n.recovery_median_hours())
            );
        }
        let t = r.total();
        let l = r.levels();
        let _ = writeln!(
            s,
            "{:<28} {:<9} {:>6}  {:<16} {:<14} {}",
            r.repo(),
            "全体",
            t.deployments(),
            duration(t.lead_time_median_hours()),
            rate(t),
            duration(t.recovery_median_hours())
        );
        let _ = writeln!(
            s,
            "{:<28} 段: 頻度 {}・リードタイム {}・変更障害率 {}・復元 {}（DORA 2023）",
            "",
            l.deployment_frequency().unwrap_or("-"),
            l.lead_time().unwrap_or("-"),
            l.change_failure_rate().unwrap_or("-"),
            l.recovery_time().unwrap_or("-")
        );
    }
    if out.repos().is_empty() {
        s.push_str("repo が無い（four-keys repo add で足す）\n");
    }
    s
}

fn numbers_json(n: &four_keys_client::types::Numbers) -> serde_json::Value {
    serde_json::json!({
        "deployments": n.deployments(),
        "failedDeployments": n.failed_deployments(),
        "inferredFailedDeployments": n.inferred_failed_deployments(),
        "changes": n.changes(),
        "leadTimeMedianHours": n.lead_time_median_hours(),
        "codingMedianHours": n.coding_median_hours(),
        "pickupMedianHours": n.pickup_median_hours(),
        "reviewMedianHours": n.review_median_hours(),
        "deployMedianHours": n.deploy_median_hours(),
        "changeFailureRate": n.change_failure_rate(),
        "recoveries": n.recoveries(),
        "recoveryMedianHours": n.recovery_median_hours(),
    })
}

fn report_json(
    out: &four_keys_client::operation::get_metrics::GetMetricsOutput,
) -> serde_json::Value {
    serde_json::json!({
        "from": out.from().to_string(),
        "to": out.to().to_string(),
        "repos": out.repos().iter().map(|r| serde_json::json!({
            "repo": r.repo(),
            "deployFrom": r.deploy_from(),
            "weeks": r.weeks().iter().map(|w| serde_json::json!({
                "week": w.week(),
                "monday": w.monday(),
                "numbers": numbers_json(w.numbers()),
            })).collect::<Vec<_>>(),
            "total": numbers_json(r.total()),
            "levels": {
                "deploymentFrequency": r.levels().deployment_frequency(),
                "leadTime": r.levels().lead_time(),
                "changeFailureRate": r.levels().change_failure_rate(),
                "recoveryTime": r.levels().recovery_time(),
            },
        })).collect::<Vec<_>>(),
    })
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

#[cfg(test)]
mod tests {
    use super::{fnv, shell_quote};

    #[test]
    fn 打ち直しの命令の題は_shell_の_1_重の引用() {
        assert_eq!(shell_quote("置き場が 503"), "'置き場が 503'");
        assert_eq!(shell_quote("$HOME と `x` と \\"), "'$HOME と `x` と \\'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn id_の_hash_は_repo_とバージョンで替わる() {
        assert_ne!(fnv("a/b\nv1.0.0"), fnv("a/b\nv1.0.1"));
        assert_eq!(fnv(""), 0xcbf2_9ce4_8422_2325);
    }
}
