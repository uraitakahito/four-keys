-- ci/check-sql.sh が当てるべき移行（CI が「落ちる」ことを見る。移行には入らない）。
drop trigger deployments_no_update;
update deployments set version = 'v1.0.0' where id = 'x';
