-- 障害でないと記した直しの版（AI-55・brief-36）。記し忘れの候補「直しの版で、記した障害に結ばれていない」から、
-- 読む時に外す。外すのは候補だけで、デプロイ・数には触れない。repo と版で 1 件（2 度目は 409）。戻す手は無い。
create table dismissed_versions(
  repo        text not null,
  version     text not null,
  reason      text not null,
  received_at text not null,
  primary key(repo, version)
) strict;

create trigger dismissed_versions_no_update before update on dismissed_versions begin select raise(abort, 'append-only: dismissed_versions'); end;
create trigger dismissed_versions_no_delete before delete on dismissed_versions begin select raise(abort, 'append-only: dismissed_versions'); end;
