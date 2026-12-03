-- four-keys の表（AI-55 の段 3: repo・デプロイ・障害）。取り込みの表（変更・release・デプロイの間の commit・取り込みの回）は段 5 で足す。
-- どの表も足すだけ（書き替えも消しもしない。下の trigger が断る）。替えた時も行を足し、新しい行を読む。
-- 時刻は four-keys の字（UTC・ミリ秒まで・24 字。`2026-12-04T00:00:00.000Z`）で、字の順で比べられる。
-- 外のキーは使わない（repo は名で結ぶ。repo の行は替えるたびに足すので、1 つの名に行がいくつもある）。

-- 測る repo。名ごとに、seq の大きい行が今の中身。
-- deploy_from: container（手元で動き始めた時。roster か CLI が送る）・release（release の公開）・merge（main への merge）。
-- image_aliases: 前の image の名（JSON の字の配列。`["usagescope"]`）。
-- recording_since: 記し始めた時。これより前の直しの版は、推し量りで障害とする（段 7）。
create table repos(
  seq             integer primary key autoincrement,
  name            text not null,
  deploy_from     text not null check(deploy_from in ('container', 'release', 'merge')),
  image           text,
  image_aliases   text not null default '[]',
  recording_since text,
  received_at     text not null
) strict;
create index repos_name on repos(name, seq);

-- デプロイ（動き始めた回）。id は送り手が決める（2 度送っても 1 件）。版・digest・sha のどれかが要る
-- （merge をデプロイと数える repo は sha だけ）。sha は送り手が知っている時だけ（無ければ読む時に release の tag から引く）。
-- source: roster（起こし直し）・cli（four-keys deploy）・release・merge。
create table deployments(
  seq         integer primary key autoincrement,
  id          text not null unique,
  repo        text not null,
  version     text,
  image_ref   text,
  digest      text,
  sha         text,
  started_at  text not null,
  source      text not null check(source in ('roster', 'cli', 'release', 'merge')),
  received_at text not null,
  check(version is not null or digest is not null or sha is not null)
) strict;
create index deployments_repo_started on deployments(repo, started_at, id);
create index deployments_started on deployments(started_at, id);

-- 障害の出来事。開く（open）と閉じる（close）を、それぞれ 1 行で足す。番号は 1 から（server が出す）。
-- open: repo・title・at（始まり）・version（名指した壊した版）・client_token（送り直しの印。同じ印は 1 件）。
-- close: at（閉じた時）・version（名指した直した版）。
create table incident_events(
  seq         integer primary key autoincrement,
  incident    integer not null check(incident >= 1),
  kind        text not null check(kind in ('open', 'close')),
  repo        text not null,
  title       text,
  at          text not null,
  version     text,
  client_token text unique,
  received_at text not null,
  unique(incident, kind),
  check((kind = 'open') = (title is not null))
) strict;
create index incident_events_repo on incident_events(repo, incident);

create trigger repos_no_update before update on repos begin select raise(abort, 'append-only: repos'); end;
create trigger repos_no_delete before delete on repos begin select raise(abort, 'append-only: repos'); end;
create trigger deployments_no_update before update on deployments begin select raise(abort, 'append-only: deployments'); end;
create trigger deployments_no_delete before delete on deployments begin select raise(abort, 'append-only: deployments'); end;
create trigger incident_events_no_update before update on incident_events begin select raise(abort, 'append-only: incident_events'); end;
create trigger incident_events_no_delete before delete on incident_events begin select raise(abort, 'append-only: incident_events'); end;
