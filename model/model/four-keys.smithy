$version: "2"

// four-keys の API の定義。server の骨（crates/four-keys-sdk/）と、CLI が使う呼ぶ側の crate（crates/four-keys-client/）を、
// ここから ci/gen.sh で作る。操作は段ごとに足す（段 3・4: repo・デプロイ・障害。段 5: 取り込み。段 6: 数。段 7: 推し量り・候補・取り消し）。
namespace dev.fourkeys

use aws.protocols#restJson1
use smithy.test#httpRequestTests
use smithy.test#httpResponseTests
use smithy.framework#ValidationException

/// 開発の Four Keys（デプロイの頻度・変更のリードタイム・変更障害率・復元時間）を数えるサーバー。
///
/// - URL は `http://127.0.0.1:8807/`（起こし方は[動かす](https://uraitakahito.github.io/four-keys/run.html)）。
/// - 受けるのは、`Host` が 127.0.0.1・localhost の要求だけ。`Origin` の付いた書く要求も断る（どちらも 403）。
/// - 本文を読めない時は、どの操作も 400（型は `SerializationException`）。値が決まりに合わない時の 400（`ValidationException`）は、操作ごとに書いた。
/// - 本文は 2 MiB まで（413）。5 秒で答えられなければ 503。
/// - 誤りの答えは、header `X-Amzn-Errortype` に型の名、本文に `{"message": …}`。
@restJson1
@title("four-keys")
service FourKeys {
    version: "2026-12-04"
    operations: [
        GetHealth
        PutRepo
        ListRepos
        PutDeployment
        ListDeployments
        OpenIncident
        CloseIncident
        ListIncidents
        PutChanges
        PutReleases
        PutImageVersions
        PutDeploymentCommits
        PutSyncRun
        GetSyncState
        GetMetrics
        ListChanges
        ListGaps
        VoidIncident
        VoidDeployment
        DismissGap
    ]
    errors: [
        Forbidden
        PayloadTooLarge
        InternalError
        Unavailable
    ]
}

// ---- 共通の形 ----

/// 時刻（RFC 3339）。
@timestampFormat("date-time")
timestamp DateTime

/// 次のページの印。中は読まず、前の答えの `nextToken` をそのまま渡す。
@length(min: 1, max: 512)
string NextToken

/// 1 ページの数。
@range(min: 1, max: 1000)
integer MaxResults

/// repo の名: `<owner>/<name>`（GitHub の名と同じ字）。
@pattern("^[A-Za-z0-9-]{1,39}/[A-Za-z0-9._-]{1,100}$")
string RepoName

/// GitHub の owner。
@pattern("^[A-Za-z0-9-]{1,39}$")
string Owner

/// GitHub の repo の名（owner を除く）。
@pattern("^[A-Za-z0-9._-]{1,100}$")
string Name

/// バージョン（`v1.2.3`・`1.2.3`・`v1.2.3-rc.1`）。
@pattern("^v?[0-9]+\\.[0-9]+\\.[0-9]+(-[0-9A-Za-z.-]+)?$")
string Version

/// image の名指し（`ghcr.io/<owner>/<名>:v<バージョン>` か `…@sha256:<64 字>`）。
@length(min: 1, max: 512)
string ImageRef

/// image の digest（`sha256:` と 64 字の小文字の 16 進）。
@pattern("^sha256:[0-9a-f]{64}$")
string Digest

/// git の commit（40 字の小文字の 16 進）。
@pattern("^[0-9a-f]{40}$")
string Sha

/// 送り手が決めるデプロイの id（2 度送っても 1 件にするため）。英数字・`-`・`.`・`_`・`:` で 128 字まで。
@pattern("^[A-Za-z0-9._:-]{1,128}$")
string DeploymentId

/// 何がデプロイを数える元か: `container`（手元で動き始めた時。container を起こした側か CLI が送る）・`release`（release の公開）・`merge`（main への merge）。
// enum にしないのは、smithy-rs（codegen-server 0.1.40）が、enum のある操作の要求の例から落ちる試験を作るため（castlist の ActorKind と同じ訳）。
@pattern("^(container|release|merge)$")
string DeployFrom

/// デプロイを誰が送ったか: `roster`・`cli`・`release`・`merge`。
@pattern("^(roster|cli|release|merge)$")
string DeploymentSource

/// 障害の番号（1 から。server が出す）。
@range(min: 1)
long IncidentNumber

/// 送り直しで同じ物を 2 件にしないための印。英数字・`-`・`.`・`_`・`:` で 64 字まで。
@pattern("^[A-Za-z0-9._:-]{1,64}$")
string ClientToken

/// 障害の短い題。
@length(min: 1, max: 200)
string IncidentTitle

list ImageAliases {
    member: Name
}

// ---- 誤り ----

/// 受けない要求（`Host` が 127.0.0.1・localhost でない要求・browser の中のページからの書く要求）。どの操作の前でも効く。
@error("client")
@httpError(403)
structure Forbidden {
    @required
    message: String
}

/// 本文が上限より大きい。どの操作の前でも効く。
@error("client")
@httpError(413)
structure PayloadTooLarge {
    @required
    message: String
}

/// 名指した物が無い。
@error("client")
@httpError(404)
structure NotFound {
    @required
    message: String
}

/// 同じ id の物がもうあり、中身が違う。か、閉じた障害をもう 1 度閉じる。
@error("client")
@httpError(409)
structure Conflict {
    @required
    message: String
}

/// server の中で失敗した。訳は server の記録に書き、答えの `message` は決まった字にする。
@error("server")
@httpError(500)
structure InternalError {
    @required
    message: String
}

/// 混んでいる・時間がかかりすぎた。少し待って送り直す。
@error("server")
@httpError(503)
@retryable
structure Unavailable {
    @required
    message: String
}

// ---- 動いているか ----

/// 動いているかと、four-keys の今の時刻。
// 試験の例の id は、ほかの repo の定義と 1 度に build する所（roster の cli/gen）で重ならないよう、頭に FourKeys を付ける
// （castlist の GetHealthResponse と重なり、smithy build が落ちた。0.1.1）。
@readonly
@http(method: "GET", uri: "/healthz")
@httpRequestTests([
    {
        id: "FourKeysGetHealthRequest"
        documentation: "本文も引数も無い"
        protocol: restJson1
        method: "GET"
        uri: "/healthz"
    }
])
@httpResponseTests([
    {
        id: "FourKeysGetHealthResponse"
        documentation: "状態・バージョン・今の時刻を返す"
        protocol: restJson1
        code: 200
        headers: { "Content-Type": "application/json" }
        body: """
            {"status":"ok","version":"0.1.0","now":"2026-12-04T00:00:00Z"}"""
        bodyMediaType: "application/json"
        params: { status: "ok", version: "0.1.0", now: 1796342400 }
    }
])
@tags(["動いているか"])
operation GetHealth {
    input := {}

    output := {
        /// いつも `ok`。
        @required
        status: String

        /// four-keys のバージョン。
        @required
        version: String

        /// four-keys の今の時刻。
        @required
        now: DateTime
    }
}

// ---- repo ----

/// 計測対象のリポジトリを足す・替える。替えた時も行を足し、repo ごとに新しい行を読む（同じ中身なら何も足さない）。
@idempotent
@http(method: "PUT", uri: "/api/repos/{owner}/{name}", code: 200)
@tags(["計測対象のリポジトリ"])
operation PutRepo {
    input := {
        @required
        @httpLabel
        owner: Owner

        @required
        @httpLabel
        name: Name

        @required
        deployFrom: DeployFrom

        /// container の repo の image の名（`ghcr.io/<owner>/<名>`。tag と digest を除く）。
        image: String

        /// 前の image の名（`usagescope` など）。この名で来たデプロイも、この repo の物とする。
        imageAliases: ImageAliases

        /// 記し始めた時。これより前の直しのバージョンは、推し量りで障害とする。
        recordingSince: DateTime
    }
    output := {
        @required
        repo: Repo
    }
    errors: [
        ValidationException
    ]
}

/// 計測対象のリポジトリを並べる。
@readonly
@http(method: "GET", uri: "/api/repos", code: 200)
@tags(["計測対象のリポジトリ"])
operation ListRepos {
    output := {
        @required
        repos: RepoList
    }
}

structure Repo {
    @required
    name: RepoName

    @required
    deployFrom: DeployFrom

    image: String

    imageAliases: ImageAliases

    recordingSince: DateTime

    /// この中身の行を足した時。
    @required
    updatedAt: DateTime
}

list RepoList {
    member: Repo
}

// ---- デプロイ ----

/// デプロイを記す（container を起こし直した側の知らせ・CLI の `four-keys deploy`）。同じ id で同じ中身なら何もしない（送り直しのため）。
/// バージョン・digest・sha のどれかが要る（merge をデプロイと数える repo は sha だけ）。repo は、名か、repo の image の名・前の名から引く。
@idempotent
@http(method: "PUT", uri: "/api/deployments/{id}", code: 200)
@tags(["デプロイ"])
operation PutDeployment {
    input := {
        @required
        @httpLabel
        id: DeploymentId

        /// repo の名。書かなければ imageRef の image の名から引く。
        repo: RepoName

        version: Version

        imageRef: ImageRef

        digest: Digest

        /// 送り手が知っている時だけ。
        sha: Sha

        /// 動き始めた時。
        @required
        startedAt: DateTime

        @required
        source: DeploymentSource
    }
    output := {
        @required
        deployment: Deployment

        /// 新しく足したか（false は、同じ id・同じ中身の物がもうあった）。
        @required
        created: Boolean
    }
    errors: [
        ValidationException
        NotFound
        Conflict
    ]
}

/// 記したデプロイを並べる。
@readonly
@http(method: "GET", uri: "/api/deployments", code: 200)
@tags(["デプロイ"])
operation ListDeployments {
    input := {
        @httpQuery("repo")
        repo: RepoName

        /// この時より後に動き始めた物（含む）。
        @httpQuery("from")
        from: DateTime

        /// この時より前に動き始めた物（含まない）。
        @httpQuery("to")
        to: DateTime

        @httpQuery("maxResults")
        maxResults: MaxResults

        @httpQuery("nextToken")
        nextToken: NextToken
    }
    output := {
        @required
        deployments: DeploymentList

        nextToken: NextToken
    }
    errors: [
        ValidationException
        NotFound
    ]
}

structure Deployment {
    @required
    id: DeploymentId

    @required
    repo: RepoName

    version: Version

    imageRef: ImageRef

    digest: Digest

    sha: Sha

    @required
    startedAt: DateTime

    @required
    source: DeploymentSource

    @required
    receivedAt: DateTime
}

list DeploymentList {
    member: Deployment
}

// ---- 障害 ----

/// 障害を開く（`four-keys incident open`）。壊したデプロイは、バージョンを名指せばそれ、名指さなければ
/// 始まりより前にその repo で最後に動き始めたデプロイに結ぶ。
@http(method: "POST", uri: "/api/incidents", code: 201)
@tags(["障害"])
operation OpenIncident {
    input := {
        @required
        repo: RepoName

        @required
        title: IncidentTitle

        /// 始まり。書かなければ受けた時。
        startedAt: DateTime

        /// 壊したバージョン。書かなければ時刻で見立てる。
        version: Version

        /// 送り直しの印（CLI が開くたびに新しく作って付ける）。同じ印の障害がもうあれば、新しく開かずにそれを返す
        /// （答えが届く前に時間切れになって打ち直しても、障害を 2 件にしない）。同じ印で repo か題が違えば断る。
        @idempotencyToken
        clientToken: ClientToken
    }
    output := {
        @required
        incident: Incident
    }
    errors: [
        ValidationException
        NotFound
        Conflict
    ]
}

/// 障害を閉じる（`four-keys incident close`）。直したバージョンを名指せば、そのバージョンのデプロイが動き始めた時が終わり。
/// 名指さなければ、閉じた時が終わり。
@http(method: "POST", uri: "/api/incidents/{number}/close", code: 200)
@tags(["障害"])
operation CloseIncident {
    input := {
        @required
        @httpLabel
        number: IncidentNumber

        /// 閉じた時。書かなければ受けた時。
        closedAt: DateTime

        /// 直したバージョン。
        version: Version
    }
    output := {
        @required
        incident: Incident
    }
    errors: [
        ValidationException
        NotFound
        Conflict
    ]
}

/// 記した障害を並べる。
@readonly
@http(method: "GET", uri: "/api/incidents", code: 200)
@tags(["障害"])
operation ListIncidents {
    input := {
        @httpQuery("repo")
        repo: RepoName

        /// true なら開いている物だけ。
        @httpQuery("open")
        open: Boolean
    }
    output := {
        @required
        incidents: IncidentList
    }
    errors: [
        ValidationException
        NotFound
    ]
}

structure Incident {
    @required
    number: IncidentNumber

    @required
    repo: RepoName

    @required
    title: IncidentTitle

    @required
    startedAt: DateTime

    /// 開く時に名指した壊したバージョン。
    version: Version

    /// 壊したデプロイの見立て（名指したバージョンのデプロイか、始まりより前の最後のデプロイ。無ければ空）。
    causedBy: Deployment

    closedAt: DateTime

    /// 閉じる時に名指した直したバージョン。
    fixedVersion: Version

    /// 終わり（直したバージョンのデプロイの始まりか、閉じた時）。開いている間は空。
    endedAt: DateTime
}

list IncidentList {
    member: Incident
}

// ---- 取り込み（CLI の four-keys sync が、GitHub と手元の git から読んで送る） ----

/// 取り込みの 1 回で送る数の上限。
@length(min: 0, max: 500)
list ChangeList {
    member: Change
}

/// merge した変更（PR）。merge の後は変わらないので、repo と番号で 1 件（2 度目は数えるだけで足さない）。
structure Change {
    @required
    @range(min: 1)
    number: Long

    @required
    @length(min: 0, max: 1000)
    title: String

    /// 書いた人（GitHub の login）。
    @required
    @length(min: 1, max: 100)
    author: String

    /// bot が書いた物（Dependabot など）。リードタイムから除く。
    @required
    isBot: Boolean

    /// merge した branch の名。
    @required
    @length(min: 1, max: 255)
    headRef: String

    /// 最初の commit の時（書き始め）。
    firstCommitAt: DateTime

    /// PR を開いた時。
    @required
    createdAt: DateTime

    /// 最初の review の時。
    firstReviewAt: DateTime

    @required
    mergedAt: DateTime

    @required
    mergeSha: Sha
}

/// merge した変更を足す。
@http(method: "POST", uri: "/api/repos/{owner}/{name}/changes", code: 200)
@tags(["取り込み"])
operation PutChanges {
    input := {
        @required
        @httpLabel
        owner: Owner

        @required
        @httpLabel
        name: Name

        @required
        changes: ChangeList
    }
    output := {
        /// 新しく足した数。
        @required
        added: Integer

        /// もうあった数。
        @required
        known: Integer
    }
    errors: [
        ValidationException
        NotFound
    ]
}

@length(min: 0, max: 500)
list ReleaseList {
    member: Release
}

/// release（下書きでも pre-release でもない物）。repo と tag で 1 件。
structure Release {
    @required
    @length(min: 1, max: 255)
    tag: String

    /// tag の指す commit。
    @required
    sha: Sha

    @required
    publishedAt: DateTime
}

/// release を足す。
@http(method: "POST", uri: "/api/repos/{owner}/{name}/releases", code: 200)
@tags(["取り込み"])
operation PutReleases {
    input := {
        @required
        @httpLabel
        owner: Owner

        @required
        @httpLabel
        name: Name

        @required
        releases: ReleaseList
    }
    output := {
        @required
        added: Integer

        @required
        known: Integer
    }
    errors: [
        ValidationException
        NotFound
    ]
}

@length(min: 0, max: 500)
list ImageVersionList {
    member: ImageVersion
}

/// image の digest のバージョン（ghcr の packages の記録の、バージョンと読める tag）。repo と digest で 1 件。
structure ImageVersion {
    @required
    digest: Digest

    @required
    version: Version
}

/// digest だけで起こしたデプロイのバージョンを足す（CLI の sync が ghcr の packages から読んで送る）。
/// デプロイの行は書き換えず、読む時（数・推し量り・候補・一覧）に、バージョンの無いデプロイのバージョンをこの記録から引く。
/// 同じ digest にもう違うバージョンがあれば、前の物を残して conflicts に数える。
@http(method: "POST", uri: "/api/repos/{owner}/{name}/image-versions", code: 200)
@tags(["取り込み"])
operation PutImageVersions {
    input := {
        @required
        @httpLabel
        owner: Owner

        @required
        @httpLabel
        name: Name

        @required
        versions: ImageVersionList
    }
    output := {
        @required
        added: Integer

        @required
        known: Integer

        /// 同じ digest に、もう違うバージョンがあった数。
        @required
        conflicts: Integer
    }
    errors: [
        ValidationException
        NotFound
    ]
}

@length(min: 0, max: 5000)
list ShaList {
    member: Sha
}

/// デプロイに入った commit（前に動いたデプロイとの間。手元の git の履歴から）を足す。デプロイと commit で 1 件。
@http(method: "POST", uri: "/api/deployments/{id}/commits", code: 200)
@tags(["デプロイ"])
operation PutDeploymentCommits {
    input := {
        @required
        @httpLabel
        id: DeploymentId

        @required
        shas: ShaList
    }
    output := {
        @required
        added: Integer

        @required
        known: Integer
    }
    errors: [
        ValidationException
        NotFound
    ]
}

/// 取り込みの種類: `changes`（merge した変更）・`releases`・`commits`（デプロイの間の commit）。
@pattern("^(changes|releases|commits)$")
string SyncKind

/// 取り込みの 1 回を記す。次の回は、種類ごとの最後の印（cursor）から取る。
@http(method: "POST", uri: "/api/repos/{owner}/{name}/sync-runs", code: 200)
@tags(["取り込み"])
operation PutSyncRun {
    input := {
        @required
        @httpLabel
        owner: Owner

        @required
        @httpLabel
        name: Name

        @required
        kind: SyncKind

        /// 次の回の印（changes は取れた中で最も新しい merge の時）。
        @length(min: 1, max: 255)
        cursor: String

        @required
        startedAt: DateTime

        @required
        finishedAt: DateTime

        // 名を result にしないのは、生成した Rust の Result と重なるため。
        /// 何件取ったか・何が落ちたか（人が読む字）。
        @required
        @length(min: 1, max: 1000)
        summary: String
    }
    output := {}
    errors: [
        ValidationException
        NotFound
    ]
}

/// repo の取り込みの今: 種類ごとの最後の回。
@readonly
@http(method: "GET", uri: "/api/repos/{owner}/{name}/sync-state", code: 200)
@tags(["取り込み"])
operation GetSyncState {
    input := {
        @required
        @httpLabel
        owner: Owner

        @required
        @httpLabel
        name: Name
    }
    output := {
        @required
        runs: SyncRunList
    }
    errors: [
        ValidationException
        NotFound
    ]
}

list SyncRunList {
    member: SyncRun
}

structure SyncRun {
    @required
    kind: SyncKind

    cursor: String

    @required
    startedAt: DateTime

    @required
    finishedAt: DateTime

    @required
    summary: String
}

// ---- 4 つの数（段 6） ----

/// DORA 2023 の段: `elite`・`high`・`medium`・`low`。
@pattern("^(elite|high|medium|low)$")
string LevelName

/// 数（週 1 つ、か窓の全体）。中央値は時間。元が無ければ空。
structure Numbers {
    /// 数えたデプロイ（container の repo は、前と違うバージョンが動き始めた時だけ）。
    @required
    deployments: Integer

    /// 障害の原因になった、数えたデプロイ（推し量りの障害も含む）。
    @required
    failedDeployments: Integer

    /// failedDeployments のうち、その障害が推し量りの物だけのデプロイ。
    @required
    inferredFailedDeployments: Integer

    /// リードタイムを数えた変更（bot を除く。数えたデプロイに入った物）。
    @required
    changes: Integer

    /// 変更のリードタイム（最初の commit → その変更を含むデプロイ）の中央値。
    leadTimeMedianHours: Double

    /// 書く（最初の commit → PR）の中央値。
    codingMedianHours: Double

    /// 拾う（PR → 最初の review）の中央値。
    pickupMedianHours: Double

    /// 見る（最初の review か PR → merge）の中央値。
    reviewMedianHours: Double

    /// 出す（merge → デプロイ）の中央値。
    deployMedianHours: Double

    /// 変更障害率（0〜1）。デプロイが無ければ空。
    changeFailureRate: Double

    /// 復元時間を数えた障害（閉じた物）。
    @required
    recoveries: Integer

    /// 復元時間（障害の始まり → 終わり）の中央値。
    recoveryMedianHours: Double
}

/// 窓の全体の段（DORA 2023。DevLake の閾値）。
structure Levels {
    deploymentFrequency: LevelName
    leadTime: LevelName
    changeFailureRate: LevelName
    recoveryTime: LevelName
}

structure WeekNumbers {
    /// ISO の週（`2026-W49`。UTC）。
    @required
    week: String

    /// 週の初めの月曜（`2026-11-30`）。
    @required
    monday: String

    @required
    numbers: Numbers
}

list WeekNumbersList {
    member: WeekNumbers
}

structure RepoNumbers {
    @required
    repo: RepoName

    @required
    deployFrom: DeployFrom

    @required
    weeks: WeekNumbersList

    @required
    total: Numbers

    @required
    levels: Levels
}

list RepoNumbersList {
    member: RepoNumbers
}

/// 4 つの数を、repo ごと・週ごと（ISO の週・UTC）と窓の全体で返す。
/// 窓は `from` を含み `to` を含まない。書かなければ、`to` は今の週の終わり（次の月曜）、`from` はその 12 週前。
/// 推し量り（起こし直しの記録が無い release のデプロイ・記し始める前の直しのバージョンの障害）は、既定で変更障害率とデプロイの頻度に入れ、
/// 復元時間には入れない。
@readonly
@http(method: "GET", uri: "/api/metrics", code: 200)
@tags(["数を見る"])
operation GetMetrics {
    input := {
        @httpQuery("repo")
        repo: RepoName

        /// true なら推し量りをみな使わない（記した物だけで数える）。
        @httpQuery("recordedOnly")
        recordedOnly: Boolean

        /// true なら推し量りの障害を復元時間にも混ぜる。
        @httpQuery("withInferred")
        withInferred: Boolean

        @httpQuery("from")
        from: DateTime

        @httpQuery("to")
        to: DateTime
    }
    output := {
        @required
        from: DateTime

        @required
        to: DateTime

        @required
        repos: RepoNumbersList
    }
    errors: [
        ValidationException
        NotFound
    ]
}

/// merge した変更と、そのリードタイム（時間）。まだ数えたデプロイに入っていなければ、デプロイとリードタイムは空。
structure ChangeLead {
    @required
    repo: RepoName

    @required
    number: Long

    @required
    title: String

    @required
    author: String

    @required
    isBot: Boolean

    /// 課題の Key（`ABC-12`・`t-x7k2`）。ほかの道具が、変更と課題を結ぶのに使う。
    issueKey: String

    firstCommitAt: DateTime

    @required
    createdAt: DateTime

    @required
    mergedAt: DateTime

    @required
    mergeSha: Sha

    deploymentId: DeploymentId

    deployedAt: DateTime

    leadTimeHours: Double

    codingHours: Double

    pickupHours: Double

    reviewHours: Double

    deployHours: Double
}

list ChangeLeadList {
    member: ChangeLead
}

/// merge した変更を、merge した順に並べる（窓は merge の時で、`from` を含み `to` を含まない）。
@readonly
@http(method: "GET", uri: "/api/changes", code: 200)
@tags(["数を見る"])
operation ListChanges {
    input := {
        @httpQuery("repo")
        repo: RepoName

        @httpQuery("from")
        from: DateTime

        @httpQuery("to")
        to: DateTime
    }
    output := {
        @required
        changes: ChangeLeadList
    }
    errors: [
        ValidationException
        NotFound
    ]
}

// ---- 記し忘れの候補と取り消し（段 7） ----

/// 候補の種類: `fix-without-incident`（直しのバージョンのデプロイで、記した障害に結ばれていない）・`open-too-long`（7 日を過ぎても
/// 閉じていない障害）・`unknown-version`（バージョンの読めないデプロイ）。
@pattern("^(fix-without-incident|open-too-long|unknown-version)$")
string GapKindName

structure Gap {
    @required
    repo: RepoName

    @required
    kind: GapKindName

    /// デプロイが動き始めた時か、障害の始まり。
    @required
    at: DateTime

    deploymentId: DeploymentId

    /// バージョン（直しのバージョンの候補）か digest（バージョンの読めない候補）。
    what: String

    /// 障害の番号（閉じていない候補）。
    incident: IncidentNumber

    /// 前のバージョン（直しのバージョンの候補。障害を開く時に名指すバージョン）。
    previousVersion: Version
}

list GapList {
    member: Gap
}

/// 記し忘れの候補（repo の記し始めた時より後の物。閉じていない障害はみな）。
@readonly
@http(method: "GET", uri: "/api/gaps", code: 200)
@tags(["数を見る"])
operation ListGaps {
    input := {
        @httpQuery("repo")
        repo: RepoName
    }
    output := {
        @required
        gaps: GapList
    }
    errors: [
        ValidationException
        NotFound
    ]
}

/// 取り消しの訳。
@length(min: 1, max: 500)
string VoidReason

/// 間違えて記した障害を取り消す（行は消さず、取り消しの行を足す。数・一覧・候補から除く）。同じ障害の 2 度目は 409。
@http(method: "POST", uri: "/api/incidents/{number}/void", code: 200)
@tags(["障害"])
operation VoidIncident {
    input := {
        @required
        @httpLabel
        number: IncidentNumber

        @required
        reason: VoidReason
    }
    output := {}
    errors: [
        ValidationException
        NotFound
        Conflict
    ]
}

/// 間違えて記したデプロイを取り消す（行は消さず、取り消しの行を足す。数・一覧・候補から除く）。同じデプロイの 2 度目は 409。
@http(method: "POST", uri: "/api/deployments/{id}/void", code: 200)
@tags(["デプロイ"])
operation VoidDeployment {
    input := {
        @required
        @httpLabel
        id: DeploymentId

        @required
        reason: VoidReason
    }
    output := {}
    errors: [
        ValidationException
        NotFound
        Conflict
    ]
}

/// 記し忘れの候補「直しのバージョンで、記した障害に結ばれていない」（`fix-without-incident`）を、障害でないと記して外す
/// （行を足す。外すのは候補だけで、デプロイの数・リードタイム・変更障害率・復元時間は変えない）。バージョンは、その repo に
/// 記したデプロイのある物だけ（無ければ 404）。同じバージョンの 2 度目は 409。戻す手は無い（後で障害と分かれば、障害を記せば数に入る）。
@http(method: "POST", uri: "/api/repos/{owner}/{name}/dismissed-versions", code: 200)
@tags(["数を見る"])
operation DismissGap {
    input := {
        @required
        @httpLabel
        owner: Owner

        @required
        @httpLabel
        name: Name

        @required
        version: Version

        @required
        reason: VoidReason
    }
    output := {}
    errors: [
        ValidationException
        NotFound
        Conflict
    ]
}
