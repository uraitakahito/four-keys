-- 取り消し（AI-55 の段 7・review-5 の提案 6）。間違えて記した障害とデプロイを、行を消さずに取り消す。
-- 取り消した物は、数・一覧・記し忘れの候補から除く（読む時に除く）。同じ物の取り消しは 1 件。
-- kind: incident（target は障害の番号の字）・deployment（target はデプロイの id）。
create table voids(
  seq         integer primary key autoincrement,
  kind        text not null check(kind in ('incident', 'deployment')),
  target      text not null,
  reason      text not null,
  received_at text not null,
  unique(kind, target)
) strict;

create trigger voids_no_update before update on voids begin select raise(abort, 'append-only: voids'); end;
create trigger voids_no_delete before delete on voids begin select raise(abort, 'append-only: voids'); end;
