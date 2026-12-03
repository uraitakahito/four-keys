-- 取り込みの表（AI-55 の段 5）。CLI の four-keys sync が、GitHub と手元の git から読んで送る。
-- どの表も足すだけ（下の trigger が断る）。同じ物の 2 度目は足さない（unique）。

-- merge した変更（PR）。merge の後は変わらないので、repo と番号で 1 件。
-- issue_key: 題か branch の名から読んだ課題の Key（AI-55・t-x7k2 など。無ければ空。hexascope が使用量と結ぶ）。
-- is_bot: bot が書いた物（リードタイムから除く）。時刻は four-keys の字。
create table changes(
  seq             integer primary key autoincrement,
  repo            text not null,
  number          integer not null check(number >= 1),
  title           text not null,
  author          text not null,
  is_bot          integer not null check(is_bot in (0, 1)),
  head_ref        text not null,
  issue_key       text,
  first_commit_at text,
  created_at      text not null,
  first_review_at text,
  merged_at       text not null,
  merge_sha       text not null,
  received_at     text not null,
  unique(repo, number)
) strict;
create index changes_merged on changes(merged_at, repo);
create index changes_sha on changes(repo, merge_sha);

-- release（下書きでも pre-release でもない物）。repo と tag で 1 件。sha は tag の指す commit。
create table releases(
  seq          integer primary key autoincrement,
  repo         text not null,
  tag          text not null,
  sha          text not null,
  published_at text not null,
  received_at  text not null,
  unique(repo, tag)
) strict;
create index releases_published on releases(repo, published_at);

-- デプロイに入った commit（前に動いたデプロイとの間）。デプロイと commit で 1 件。
create table deployment_commits(
  seq           integer primary key autoincrement,
  deployment_id text not null,
  sha           text not null,
  received_at   text not null,
  unique(deployment_id, sha)
) strict;
create index deployment_commits_sha on deployment_commits(sha);

-- 取り込みの回。repo と種類ごとに、seq の大きい行が最後の回。
create table sync_runs(
  seq         integer primary key autoincrement,
  repo        text not null,
  kind        text not null check(kind in ('changes', 'releases', 'commits')),
  cursor      text,
  started_at  text not null,
  finished_at text not null,
  result      text not null,
  received_at text not null
) strict;
create index sync_runs_repo on sync_runs(repo, kind, seq);

create trigger changes_no_update before update on changes begin select raise(abort, 'append-only: changes'); end;
create trigger changes_no_delete before delete on changes begin select raise(abort, 'append-only: changes'); end;
create trigger releases_no_update before update on releases begin select raise(abort, 'append-only: releases'); end;
create trigger releases_no_delete before delete on releases begin select raise(abort, 'append-only: releases'); end;
create trigger deployment_commits_no_update before update on deployment_commits begin select raise(abort, 'append-only: deployment_commits'); end;
create trigger deployment_commits_no_delete before delete on deployment_commits begin select raise(abort, 'append-only: deployment_commits'); end;
create trigger sync_runs_no_update before update on sync_runs begin select raise(abort, 'append-only: sync_runs'); end;
create trigger sync_runs_no_delete before delete on sync_runs begin select raise(abort, 'append-only: sync_runs'); end;
