CREATE TABLE recordings (
    system_id int,
    tgid int,
    ts timestamp without time zone,
    length_ms int not null,
    file_url varchar(256) not null,
    PRIMARY KEY (system_id, tgid, ts)
);