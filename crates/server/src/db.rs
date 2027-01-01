//! SQLite の DB（足すだけの表。migrations/）。書く接続は 1 本、読む接続は [`READS`] 本。
//!
//! 時刻は four-keys の字（UTC・ミリ秒まで・24 字）で残し、字の順で比べる（[`stamp`]）。
use std::path::Path;
use std::time::Duration;

use sqlx::migrate::Migrator;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};
use time::OffsetDateTime;

/// 書く接続を待つ長さ。過ぎれば混んでいる（503）。
pub const WRITE_WAIT: Duration = Duration::from_secs(2);
/// 読む接続を待つ長さ。
pub const READ_WAIT: Duration = Duration::from_secs(3);
/// 読む接続の数。
pub const READS: u32 = 4;

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// 開いた DB。
pub struct Db {
    read: SqlitePool,
    write: SqlitePool,
}

/// 開けない訳。
#[derive(Debug)]
pub enum OpenError {
    Db(sqlx::Error),
    Migrate(sqlx::migrate::MigrateError),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Db(e) => write!(f, "DB を開けない: {e}"),
            OpenError::Migrate(e) => write!(f, "DB の移行に落ちた: {e}"),
        }
    }
}

impl std::error::Error for OpenError {}

/// 書けない訳。
#[derive(Debug)]
pub enum WriteError {
    /// 書く接続を待ちきれなかった（503）。
    Busy,
    /// 名指した物が無い（404）。
    NotFound(String),
    /// 同じ id で違う中身・閉じた障害をもう 1 度閉じる（409）。
    Conflict(String),
    /// 中身の誤り（400）。
    Invalid(String),
    Db(sqlx::Error),
}

impl From<sqlx::Error> for WriteError {
    fn from(e: sqlx::Error) -> Self {
        match e {
            sqlx::Error::PoolTimedOut => WriteError::Busy,
            e => WriteError::Db(e),
        }
    }
}

/// 時刻を DB の字にする（UTC・ミリ秒まで・24 字。ミリ秒より下は切る）。
pub fn stamp(t: OffsetDateTime) -> String {
    let t = t.to_offset(time::UtcOffset::UTC);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        t.year().clamp(0, 9999),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute(),
        t.second(),
        t.millisecond()
    )
}

/// 今の時刻の字。
pub fn now() -> String {
    stamp(OffsetDateTime::now_utc())
}

/// repo の 1 行（その名の今の中身）。
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct RepoRow {
    pub name: String,
    pub deploy_from: String,
    pub image: Option<String>,
    /// JSON の字の配列。
    pub image_aliases: String,
    pub recording_since: Option<String>,
    pub received_at: String,
}

/// 足す repo の中身。
pub struct NewRepo<'a> {
    pub name: &'a str,
    pub deploy_from: &'a str,
    pub image: Option<&'a str>,
    pub image_aliases: &'a [String],
    pub recording_since: Option<String>,
}

/// デプロイの 1 行。
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct DeploymentRow {
    pub id: String,
    pub repo: String,
    pub version: Option<String>,
    pub image_ref: Option<String>,
    pub digest: Option<String>,
    pub sha: Option<String>,
    pub started_at: String,
    pub source: String,
    pub received_at: String,
}

/// 足すデプロイの中身（repo は引いた後）。
pub struct NewDeployment<'a> {
    pub id: &'a str,
    pub repo: &'a str,
    pub version: Option<&'a str>,
    pub image_ref: Option<&'a str>,
    pub digest: Option<&'a str>,
    pub sha: Option<&'a str>,
    pub started_at: &'a str,
    pub source: &'a str,
    /// repo が送られた物か（false は image から引いた。同じ id の 2 度目の比べで、repo を見ない）。
    pub sent_repo: bool,
}

/// 障害の 1 つ（開く行と、あれば閉じる行を合わせた物）。
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct IncidentRow {
    pub number: i64,
    pub repo: String,
    pub title: String,
    pub started_at: String,
    pub version: Option<String>,
    pub closed_at: Option<String>,
    pub fixed_version: Option<String>,
}

/// 足す変更（時刻は four-keys の字）。
pub struct NewChange {
    pub number: i64,
    pub title: String,
    pub author: String,
    pub is_bot: bool,
    pub head_ref: String,
    pub issue_key: Option<String>,
    pub first_commit_at: Option<String>,
    pub created_at: String,
    pub first_review_at: Option<String>,
    pub merged_at: String,
    pub merge_sha: String,
}

/// merge した変更の 1 行。
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ChangeRow {
    pub repo: String,
    pub number: i64,
    pub title: String,
    pub author: String,
    pub is_bot: bool,
    pub head_ref: String,
    pub issue_key: Option<String>,
    pub first_commit_at: Option<String>,
    pub created_at: String,
    pub first_review_at: Option<String>,
    pub merged_at: String,
    pub merge_sha: String,
}

/// 足す release。
pub struct NewRelease {
    pub tag: String,
    pub sha: String,
    pub published_at: String,
}

/// 取り込みの 1 回。
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SyncRunRow {
    pub kind: String,
    pub cursor: Option<String>,
    pub started_at: String,
    pub finished_at: String,
    pub result: String,
}

/// デプロイを並べる絞り。
pub struct DeploymentFilter<'a> {
    pub repo: Option<&'a str>,
    pub from: Option<String>,
    pub to: Option<String>,
    /// 前のページの最後の行（started_at・id）。この後から。
    pub after: Option<(String, String)>,
    pub limit: i64,
}

const REPOS: &str = "select name, deploy_from, image, image_aliases, recording_since, received_at
  from repos r where seq = (select max(seq) from repos where name = r.name) order by name";
const REPO: &str = "select name, deploy_from, image, image_aliases, recording_since, received_at
  from repos where name = ?1 order by seq desc limit 1";
const DEPLOYMENT: &str =
    "select id, repo, version, image_ref, digest, sha, started_at, source, received_at
  from deployments where id = ?1";
/// 障害を読む SQL の頭（開く行に、あれば閉じる行を合わせる）。concat! で後ろを足すので macro にする（sqlx は静かな字だけを受ける）。
macro_rules! incidents_sql {
    () => {
        "select o.incident as number, o.repo, o.title, o.at as started_at, o.version,
    c.at as closed_at, c.version as fixed_version
  from incident_events o left join incident_events c on c.incident = o.incident and c.kind = 'close'
  where o.kind = 'open'
    and cast(o.incident as text) not in (select target from voids where kind = 'incident')"
    };
}

impl Db {
    /// 開き、移行を当てる。
    pub async fn open(path: &Path) -> Result<Self, OpenError> {
        // 一時の物は memory に置く（動かす image には /tmp が無い）。
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(Duration::from_secs(5))
            .pragma("temp_store", "MEMORY");
        let write = SqlitePoolOptions::new()
            .max_connections(1)
            .acquire_timeout(WRITE_WAIT)
            .connect_with(options.clone())
            .await
            .map_err(OpenError::Db)?;
        MIGRATOR.run(&write).await.map_err(OpenError::Migrate)?;
        let read = SqlitePoolOptions::new()
            .max_connections(READS)
            .acquire_timeout(READ_WAIT)
            .connect_with(options.read_only(true))
            .await
            .map_err(OpenError::Db)?;
        Ok(Self { read, write })
    }

    pub async fn close(&self) {
        self.read.close().await;
        self.write.close().await;
    }

    // ---- repo ----

    /// repo を足す。その名の今の中身と同じなら足さない（false）。
    pub async fn put_repo(&self, repo: &NewRepo<'_>) -> Result<(RepoRow, bool), WriteError> {
        let aliases = serde_json::to_string(repo.image_aliases)
            .map_err(|e| WriteError::Invalid(e.to_string()))?;
        let mut tx = self.write.begin().await?;
        let current: Option<RepoRow> = sqlx::query_as(REPO)
            .bind(repo.name)
            .fetch_optional(&mut *tx)
            .await?;
        if let Some(current) = current
            && current.deploy_from == repo.deploy_from
            && current.image.as_deref() == repo.image
            && current.image_aliases == aliases
            && current.recording_since == repo.recording_since
        {
            return Ok((current, false));
        }
        sqlx::query(
            "insert into repos(name, deploy_from, image, image_aliases, recording_since, received_at)
             values (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .bind(repo.name)
        .bind(repo.deploy_from)
        .bind(repo.image)
        .bind(&aliases)
        .bind(&repo.recording_since)
        .bind(now())
        .execute(&mut *tx)
        .await?;
        let row: RepoRow = sqlx::query_as(REPO)
            .bind(repo.name)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok((row, true))
    }

    /// repo の今の中身をみな（名の順）。
    pub async fn repos(&self) -> Result<Vec<RepoRow>, sqlx::Error> {
        sqlx::query_as(REPOS).fetch_all(&self.read).await
    }

    /// 1 つの repo の今の中身。
    pub async fn repo(&self, name: &str) -> Result<Option<RepoRow>, sqlx::Error> {
        sqlx::query_as(REPO)
            .bind(name)
            .fetch_optional(&self.read)
            .await
    }

    // ---- デプロイ ----

    /// デプロイを足す。同じ id で同じ中身なら足さない（false）。同じ id で違う中身は断る。
    pub async fn put_deployment(
        &self,
        d: &NewDeployment<'_>,
    ) -> Result<(DeploymentRow, bool), WriteError> {
        let mut tx = self.write.begin().await?;
        let before: Option<DeploymentRow> = sqlx::query_as(DEPLOYMENT)
            .bind(d.id)
            .fetch_optional(&mut *tx)
            .await?;
        if let Some(before) = before {
            let same = (!d.sent_repo || before.repo == d.repo)
                && before.version.as_deref() == d.version
                && before.image_ref.as_deref() == d.image_ref
                && before.digest.as_deref() == d.digest
                && before.sha.as_deref() == d.sha
                && before.started_at == d.started_at
                && before.source == d.source;
            return if same {
                Ok((before, false))
            } else {
                Err(WriteError::Conflict(format!(
                    "デプロイ {} は、違う中身でもうある",
                    d.id
                )))
            };
        }
        sqlx::query(
            "insert into deployments(id, repo, version, image_ref, digest, sha, started_at, source, received_at)
             values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )
        .bind(d.id)
        .bind(d.repo)
        .bind(d.version)
        .bind(d.image_ref)
        .bind(d.digest)
        .bind(d.sha)
        .bind(d.started_at)
        .bind(d.source)
        .bind(now())
        .execute(&mut *tx)
        .await?;
        let row: DeploymentRow = sqlx::query_as(DEPLOYMENT)
            .bind(d.id)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok((row, true))
    }

    /// デプロイを、動き始めた順（started_at・id）に並べる。
    pub async fn deployments(
        &self,
        f: &DeploymentFilter<'_>,
    ) -> Result<Vec<DeploymentRow>, sqlx::Error> {
        let (after_at, after_id) = f.after.clone().unzip();
        sqlx::query_as(
            "select d.id, d.repo, coalesce(d.version, iv.version) as version, d.image_ref, d.digest, d.sha,
                    d.started_at, d.source, d.received_at
             from deployments d
             left join image_versions iv on iv.repo = d.repo and iv.digest = d.digest and d.version is null
             where d.id not in (select target from voids where kind = 'deployment')
               and (?1 is null or d.repo = ?1)
               and (?2 is null or d.started_at >= ?2)
               and (?3 is null or d.started_at < ?3)
               and (?4 is null or (d.started_at, d.id) > (?4, ?5))
             order by d.started_at, d.id limit ?6",
        )
        .bind(f.repo)
        .bind(&f.from)
        .bind(&f.to)
        .bind(after_at)
        .bind(after_id)
        .bind(f.limit)
        .fetch_all(&self.read)
        .await
    }

    /// 1 つの repo のデプロイをみな（障害を結ぶため）。
    pub async fn deployments_of(&self, repo: &str) -> Result<Vec<DeploymentRow>, sqlx::Error> {
        sqlx::query_as(
            "select d.id, d.repo, coalesce(d.version, iv.version) as version, d.image_ref, d.digest, d.sha,
                    d.started_at, d.source, d.received_at
             from deployments d
             left join image_versions iv on iv.repo = d.repo and iv.digest = d.digest and d.version is null
             where d.repo = ?1 and d.id not in (select target from voids where kind = 'deployment')
             order by d.started_at, d.id",
        )
        .bind(repo)
        .fetch_all(&self.read)
        .await
    }

    // ---- 障害 ----

    /// 障害を開き、番号を返す（今までの最大 + 1）。同じ送り直しの印の障害がもうあれば、新しく開かずにその番号を返す
    /// （repo か題が違えば断る）。
    pub async fn open_incident(
        &self,
        repo: &str,
        title: &str,
        at: &str,
        version: Option<&str>,
        client_token: Option<&str>,
    ) -> Result<i64, WriteError> {
        let mut tx = self.write.begin().await?;
        if let Some(token) = client_token {
            let before: Option<(i64, String, Option<String>)> = sqlx::query_as(
                "select incident, repo, title from incident_events where client_token = ?1",
            )
            .bind(token)
            .fetch_optional(&mut *tx)
            .await?;
            if let Some((number, before_repo, before_title)) = before {
                let voided: Option<(i64,)> = sqlx::query_as(
                    "select 1 from voids where kind = 'incident' and target = cast(?1 as text)",
                )
                .bind(number)
                .fetch_optional(&mut *tx)
                .await?;
                if voided.is_some() {
                    return Err(WriteError::Conflict(format!(
                        "送り直しの印 {token} の障害 {number} は取り消してある"
                    )));
                }
                return if before_repo == repo && before_title.as_deref() == Some(title) {
                    Ok(number)
                } else {
                    Err(WriteError::Conflict(format!(
                        "送り直しの印 {token} の障害 {number} は、違う repo か題でもうある"
                    )))
                };
            }
        }
        let (number,): (i64,) =
            sqlx::query_as("select coalesce(max(incident), 0) + 1 from incident_events")
                .fetch_one(&mut *tx)
                .await?;
        sqlx::query(
            "insert into incident_events(incident, kind, repo, title, at, version, client_token, received_at)
             values (?1, 'open', ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .bind(number)
        .bind(repo)
        .bind(title)
        .bind(at)
        .bind(version)
        .bind(client_token)
        .bind(now())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(number)
    }

    /// 障害を閉じる。無ければ・もう閉じていれば断る。
    pub async fn close_incident(
        &self,
        number: i64,
        at: &str,
        version: Option<&str>,
    ) -> Result<(), WriteError> {
        let mut tx = self.write.begin().await?;
        let rows: Vec<(String, String)> =
            sqlx::query_as("select kind, repo from incident_events where incident = ?1")
                .bind(number)
                .fetch_all(&mut *tx)
                .await?;
        let Some((_, repo)) = rows.iter().find(|(kind, _)| kind == "open") else {
            return Err(WriteError::NotFound(format!("障害 {number} は無い")));
        };
        if rows.iter().any(|(kind, _)| kind == "close") {
            return Err(WriteError::Conflict(format!(
                "障害 {number} はもう閉じている"
            )));
        }
        sqlx::query(
            "insert into incident_events(incident, kind, repo, title, at, version, received_at)
             values (?1, 'close', ?2, null, ?3, ?4, ?5)",
        )
        .bind(number)
        .bind(repo)
        .bind(at)
        .bind(version)
        .bind(now())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// 障害を番号の順に。repo と、開いている物だけ、で絞れる。
    pub async fn incidents(
        &self,
        repo: Option<&str>,
        open_only: bool,
    ) -> Result<Vec<IncidentRow>, sqlx::Error> {
        sqlx::query_as(concat!(
            incidents_sql!(),
            " and (?1 is null or o.repo = ?1) and (?2 = 0 or c.incident is null) order by o.incident"
        ))
        .bind(repo)
        .bind(open_only)
        .fetch_all(&self.read)
        .await
    }

    /// 1 つの障害。
    pub async fn incident(&self, number: i64) -> Result<Option<IncidentRow>, sqlx::Error> {
        sqlx::query_as(concat!(incidents_sql!(), " and o.incident = ?1"))
            .bind(number)
            .fetch_optional(&self.write)
            .await
    }

    // ---- 取り込み ----

    /// merge した変更を足す（repo と番号で 1 件）。足した数と、もうあった数。
    pub async fn put_changes(
        &self,
        repo: &str,
        changes: &[NewChange],
    ) -> Result<(i64, i64), WriteError> {
        let mut tx = self.write.begin().await?;
        let received = now();
        let mut added = 0;
        for c in changes {
            let r = sqlx::query(
                "insert into changes(repo, number, title, author, is_bot, head_ref, issue_key, first_commit_at,
                   created_at, first_review_at, merged_at, merge_sha, received_at)
                 values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 on conflict(repo, number) do nothing",
            )
            .bind(repo)
            .bind(c.number)
            .bind(&c.title)
            .bind(&c.author)
            .bind(c.is_bot)
            .bind(&c.head_ref)
            .bind(&c.issue_key)
            .bind(&c.first_commit_at)
            .bind(&c.created_at)
            .bind(&c.first_review_at)
            .bind(&c.merged_at)
            .bind(&c.merge_sha)
            .bind(&received)
            .execute(&mut *tx)
            .await?;
            added += i64::try_from(r.rows_affected()).unwrap_or(0);
        }
        tx.commit().await?;
        Ok((added, i64::try_from(changes.len()).unwrap_or(0) - added))
    }

    /// release を足す（repo と tag で 1 件）。
    pub async fn put_releases(
        &self,
        repo: &str,
        releases: &[NewRelease],
    ) -> Result<(i64, i64), WriteError> {
        let mut tx = self.write.begin().await?;
        let received = now();
        let mut added = 0;
        for r in releases {
            let done = sqlx::query(
                "insert into releases(repo, tag, sha, published_at, received_at) values (?1, ?2, ?3, ?4, ?5)
                 on conflict(repo, tag) do nothing",
            )
            .bind(repo)
            .bind(&r.tag)
            .bind(&r.sha)
            .bind(&r.published_at)
            .bind(&received)
            .execute(&mut *tx)
            .await?;
            added += i64::try_from(done.rows_affected()).unwrap_or(0);
        }
        tx.commit().await?;
        Ok((added, i64::try_from(releases.len()).unwrap_or(0) - added))
    }

    /// image の digest のバージョンを足す（repo と digest で 1 件）。足した数・同じ物がもうあった数・違うバージョンがもうあった数を返す。
    pub async fn put_image_versions(
        &self,
        repo: &str,
        versions: &[(String, String)],
    ) -> Result<(i64, i64, i64), WriteError> {
        let mut tx = self.write.begin().await?;
        let received = now();
        let (mut added, mut known, mut conflicts) = (0, 0, 0);
        for (digest, version) in versions {
            let before: Option<(String,)> = sqlx::query_as(
                "select version from image_versions where repo = ?1 and digest = ?2",
            )
            .bind(repo)
            .bind(digest)
            .fetch_optional(&mut *tx)
            .await?;
            match before {
                Some((v,)) if &v == version => known += 1,
                Some(_) => conflicts += 1,
                None => {
                    sqlx::query(
                        "insert into image_versions(repo, digest, version, received_at) values (?1, ?2, ?3, ?4)",
                    )
                    .bind(repo)
                    .bind(digest)
                    .bind(version)
                    .bind(&received)
                    .execute(&mut *tx)
                    .await?;
                    added += 1;
                }
            }
        }
        tx.commit().await?;
        Ok((added, known, conflicts))
    }

    /// デプロイに入った commit を足す（デプロイと commit で 1 件）。デプロイが無ければ断る。
    pub async fn put_deployment_commits(
        &self,
        id: &str,
        shas: &[String],
    ) -> Result<(i64, i64), WriteError> {
        let mut tx = self.write.begin().await?;
        let known: Option<(String,)> = sqlx::query_as("select id from deployments where id = ?1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        if known.is_none() {
            return Err(WriteError::NotFound(format!("デプロイ {id} は無い")));
        }
        let received = now();
        let mut added = 0;
        for sha in shas {
            let done = sqlx::query(
                "insert into deployment_commits(deployment_id, sha, received_at) values (?1, ?2, ?3)
                 on conflict(deployment_id, sha) do nothing",
            )
            .bind(id)
            .bind(sha)
            .bind(&received)
            .execute(&mut *tx)
            .await?;
            added += i64::try_from(done.rows_affected()).unwrap_or(0);
        }
        tx.commit().await?;
        Ok((added, i64::try_from(shas.len()).unwrap_or(0) - added))
    }

    /// 取り込みの 1 回を足す。
    pub async fn put_sync_run(&self, run: &SyncRunRow, repo: &str) -> Result<(), WriteError> {
        sqlx::query(
            "insert into sync_runs(repo, kind, cursor, started_at, finished_at, result, received_at)
             values (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .bind(repo)
        .bind(&run.kind)
        .bind(&run.cursor)
        .bind(&run.started_at)
        .bind(&run.finished_at)
        .bind(&run.result)
        .bind(now())
        .execute(&self.write)
        .await?;
        Ok(())
    }

    /// repo の、種類ごとの最後の取り込みの回。
    pub async fn sync_state(&self, repo: &str) -> Result<Vec<SyncRunRow>, sqlx::Error> {
        sqlx::query_as(
            "select kind, cursor, started_at, finished_at, result from sync_runs s
             where repo = ?1 and seq = (select max(seq) from sync_runs where repo = s.repo and kind = s.kind)
             order by kind",
        )
        .bind(repo)
        .fetch_all(&self.read)
        .await
    }

    // ---- 数の元 ----

    /// 1 つの repo の、merge した変更をみな（merge の順）。
    pub async fn changes_of(&self, repo: &str) -> Result<Vec<ChangeRow>, sqlx::Error> {
        sqlx::query_as(
            "select repo, number, title, author, is_bot, head_ref, issue_key, first_commit_at, created_at,
               first_review_at, merged_at, merge_sha
             from changes where repo = ?1 order by merged_at, number",
        )
        .bind(repo)
        .fetch_all(&self.read)
        .await
    }

    /// 1 つの repo の、デプロイに入った commit をみな（デプロイの id と sha）。
    pub async fn commits_of(&self, repo: &str) -> Result<Vec<(String, String)>, sqlx::Error> {
        sqlx::query_as(
            "select c.deployment_id, c.sha from deployment_commits c join deployments d on d.id = c.deployment_id
             where d.repo = ?1",
        )
        .bind(repo)
        .fetch_all(&self.read)
        .await
    }

    // ---- 推し量りの元と取り消し ----

    /// 1 つの repo の release をみな（公開の順）。
    pub async fn releases_of(&self, repo: &str) -> Result<Vec<(String, String)>, sqlx::Error> {
        sqlx::query_as(
            "select tag, published_at from releases where repo = ?1 order by published_at, tag",
        )
        .bind(repo)
        .fetch_all(&self.read)
        .await
    }

    /// 取り消す。取り消していない物が無ければ 404、もう取り消していれば 409。
    pub async fn put_void(&self, kind: &str, target: &str, reason: &str) -> Result<(), WriteError> {
        let mut tx = self.write.begin().await?;
        let exists: Option<(i64,)> = match kind {
            "incident" => sqlx::query_as(
                "select 1 from incident_events where kind = 'open' and cast(incident as text) = ?1",
            )
            .bind(target)
            .fetch_optional(&mut *tx)
            .await?,
            _ => {
                sqlx::query_as("select 1 from deployments where id = ?1")
                    .bind(target)
                    .fetch_optional(&mut *tx)
                    .await?
            }
        };
        if exists.is_none() {
            let what = if kind == "incident" {
                "障害"
            } else {
                "デプロイ"
            };
            return Err(WriteError::NotFound(format!("{what} {target} は無い")));
        }
        let done = sqlx::query(
            "insert into voids(kind, target, reason, received_at) values (?1, ?2, ?3, ?4)
             on conflict(kind, target) do nothing",
        )
        .bind(kind)
        .bind(target)
        .bind(reason)
        .bind(now())
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            return Err(WriteError::Conflict(format!(
                "{target} はもう取り消してある"
            )));
        }
        tx.commit().await?;
        Ok(())
    }

    /// 1 つの repo の、記録のあるデプロイのバージョンを全て（取り消した物も含む）。
    pub async fn recorded_versions_of(&self, repo: &str) -> Result<Vec<String>, sqlx::Error> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "select distinct coalesce(d.version, iv.version) from deployments d
             left join image_versions iv on iv.repo = d.repo and iv.digest = d.digest and d.version is null
             where d.repo = ?1 and coalesce(d.version, iv.version) is not null",
        )
        .bind(repo)
        .fetch_all(&self.read)
        .await?;
        Ok(rows.into_iter().map(|(v,)| v).collect())
    }

    /// 直しのバージョンを障害でないと記す（repo とバージョンで 1 件）。その repo に、そのバージョンの記したデプロイが無ければ断る。2 度目は 409。
    pub async fn put_dismissed_version(
        &self,
        repo: &str,
        version: &str,
        reason: &str,
    ) -> Result<(), WriteError> {
        let mut tx = self.write.begin().await?;
        let exists: Option<(i64,)> = sqlx::query_as(
            "select 1 from deployments d
             left join image_versions iv on iv.repo = d.repo and iv.digest = d.digest and d.version is null
             where d.repo = ?1 and coalesce(d.version, iv.version) = ?2",
        )
        .bind(repo)
        .bind(version)
        .fetch_optional(&mut *tx)
        .await?;
        if exists.is_none() {
            return Err(WriteError::NotFound(format!(
                "{repo} に {version} のデプロイは無い"
            )));
        }
        let done = sqlx::query(
            "insert into dismissed_versions(repo, version, reason, received_at) values (?1, ?2, ?3, ?4)
             on conflict(repo, version) do nothing",
        )
        .bind(repo)
        .bind(version)
        .bind(reason)
        .bind(now())
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            return Err(WriteError::Conflict(format!(
                "{repo} の {version} は、もう障害でないと記してある"
            )));
        }
        tx.commit().await?;
        Ok(())
    }

    /// 1 つの repo の、障害でないと記したバージョン。
    pub async fn dismissed_versions_of(&self, repo: &str) -> Result<Vec<String>, sqlx::Error> {
        let rows: Vec<(String,)> =
            sqlx::query_as("select version from dismissed_versions where repo = ?1")
                .bind(repo)
                .fetch_all(&self.read)
                .await?;
        Ok(rows.into_iter().map(|(v,)| v).collect())
    }

    /// repo を初めて足した時（記し始めた時の既定）。
    pub async fn repo_added_at(&self, repo: &str) -> Result<Option<String>, sqlx::Error> {
        let row: (Option<String>,) =
            sqlx::query_as("select min(received_at) from repos where name = ?1")
                .bind(repo)
                .fetch_one(&self.read)
                .await?;
        Ok(row.0)
    }
}
