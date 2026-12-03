-- image の digest の版（AI-55・review-24）。digest だけで起こしたデプロイの版を、CLI の sync が ghcr の packages の
-- 記録（版と読める tag）から読んで送る。デプロイの行は書き換えず、読む時に、版の無いデプロイの版をここから引く。
-- repo と digest で 1 件（同じ digest に違う版が来たら、前の物を残す）。
create table image_versions(
  repo        text not null,
  digest      text not null,
  version     text not null,
  received_at text not null,
  primary key(repo, digest)
) strict;

create trigger image_versions_no_update before update on image_versions begin select raise(abort, 'append-only: image_versions'); end;
create trigger image_versions_no_delete before delete on image_versions begin select raise(abort, 'append-only: image_versions'); end;
