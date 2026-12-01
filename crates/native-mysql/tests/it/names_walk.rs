//! Readable table names and history foreign keys against a real server (the same walk the
//! Postgres package runs). Not installed on every machine: set KYUBI_TEST_MYSQL to its settings,
//! for example `host=127.0.0.1 port=... database=kyubi_names tls=disabled username=... password=...`
//! on an empty database, then:
//! cargo test -p native-mysql --test main -- names_walk:: --ignored --nocapture
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[tokio::test]
#[ignore = "needs a real server: set KYUBI_TEST_MYSQL"]
async fn readable_names_rename_keeping_rows_and_history_tables_get_real_foreign_keys() {
    let (settings, credentials) =
        kyubi_sql_sink::names_walk::from_env("KYUBI_TEST_MYSQL", &native_mysql::DOCUMENTS)
            .expect("set KYUBI_TEST_MYSQL to the server's settings");
    kyubi_sql_sink::names_walk::walk::<native_mysql::Mysql>(
        &native_mysql::DOCUMENTS,
        &settings,
        &credentials,
        "kyubi_n",
        "",
    )
    .await;
}
