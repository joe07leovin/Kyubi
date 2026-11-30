//! One walk for every SQL package against its real server (Postgres here; MySQL and SQL Server
//! on a machine that has them): an output signed before names keeps its tables' names; a signed
//! contract renames them keeping every row and resumes from its bookmark; the history tables get
//! real FOREIGN KEY constraints, rows already there that break one are reported and kept; a
//! second contract in the same database writes under its suffixed names beside the first;
//! hostile or reserved names are refused before anything runs. EXAMPLE data only.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]
use crate::{Connect, Database, Documents, Driver, deliver_named, profile::Planned};
use kyubi_adapter_contract::{adapter_sink::MappedLine, connection_setup::SetupDraft};
use kyubi_credentials::CredentialValues;

fn line(part: &str, field: &str) -> MappedLine {
    MappedLine {
        part: part.into(),
        field: field.into(),
        layout_column: false,
    }
}

/// The contract's table lines, every name `prefix` + readable + `suffix`.
#[must_use]
pub fn tables(prefix: &str, suffix: &str) -> Vec<MappedLine> {
    let mut out = Vec::new();
    for (entity, plural) in [("asset", "assets"), ("part", "parts"), ("point", "points")] {
        for kind in ["current", "history", "ids"] {
            out.push(line(
                &format!("table:{entity}.{kind}"),
                &format!("{prefix}{plural}_{kind}{suffix}"),
            ));
        }
    }
    out
}

async fn count<D: Driver + ?Sized>(db: &mut D, table: &str, filter: &str) -> u64 {
    db.scalar(&format!("SELECT COUNT(*) FROM {table}{filter}"))
        .await
        .unwrap()
        .unwrap_or_default()
        .trim()
        .parse()
        .unwrap()
}

async fn listed<D: Driver + ?Sized>(db: &mut D, plan: &crate::profile::SqlPlan) -> Vec<String> {
    let text = db
        .query(plan.catalog_tables.as_deref().unwrap(), &[])
        .await
        .unwrap()
        .unwrap_or_else(|| "[]".into());
    let names: Vec<String> = serde_json::from_str(&text).unwrap();
    names.into_iter().map(|n| n.to_ascii_lowercase()).collect()
}

fn base_type(sql: &str) -> String {
    sql.trim()
        .to_ascii_uppercase()
        .split(['(', ' '])
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// Run the walk. `settings` and `credentials` reach an empty database the caller owns; `base` is
/// a fresh table base; table names start with `prefix` (empty on a database made for the test).
///
/// # Panics
/// Any step does not give what it should.
pub async fn walk<D: Connect>(
    documents: &Documents<'_>,
    settings: &SetupDraft,
    credentials: &CredentialValues,
    base: &str,
    prefix: &str,
) {
    let plan = documents.sql_plan().unwrap().unwrap();
    let mut settings = settings.clone();
    settings.values.insert("table".into(), base.into());
    settings
        .values
        .insert(crate::layout::model_setting().unwrap(), "tables".into());
    let log = kyubi_core::testing::sample_log();
    let open = |settings: SetupDraft| {
        let plan = plan.clone();
        let log = log.clone();
        async move {
            let (driver, _) = D::connect_profile(&settings, credentials, &plan)
                .await
                .unwrap();
            let mut writer = crate::writer(documents, &settings).unwrap();
            writer.open(log);
            let mut db = Planned::new(driver, plan, &settings, writer).unwrap();
            db.prepare().await.unwrap();
            db
        }
    };
    let (mut raw, _) = D::connect_profile(&settings, credentials, &plan)
        .await
        .unwrap();
    let evidence = kyubi_context_contract::testing::evidence();

    // 1. An output signed before names: its tables keep the names it always had.
    let mut db = open(settings.clone()).await;
    let through = deliver_named(&mut db, &log, None, evidence[..3].to_vec())
        .await
        .unwrap();
    assert_eq!(through.get(), 3);
    let before = listed(&mut raw, &plan).await;
    let own_assets = format!("{base}_assets");
    let own_current = before
        .iter()
        .find(|n| n.starts_with(&format!("{base}_current_asset_")))
        .cloned()
        .expect("the current asset table under its own name");
    let readable = format!("{prefix}assets_current");
    assert!(before.contains(&own_assets), "{before:?}");
    assert!(
        !before.contains(&readable),
        "unsigned, yet renamed: {before:?}"
    );
    let assets = count(&mut raw, &own_assets, "").await;
    let current = count(&mut raw, &own_current, "").await;
    assert!(assets > 0 && current > 0);
    // A row already there that no asset ever had: reported when the keys come, never deleted.
    raw.statement(&format!("INSERT INTO {base}_parts (log,id,version,edition,valid_from,valid_to,signature,parent,child) VALUES ('{}','dangling','v0','e0',0,NULL,'s','nobody','nobody')", log.genesis())).await.unwrap();

    // 2. Hostile or reserved names: refused before anything runs, the tables as they were.
    let long = "a".repeat(plan.identifier_bytes.map_or(200, |n| n.get() + 1));
    for bad in ["x; DROP TABLE y", "a\"b", "select", "table", long.as_str()] {
        let mut lines = tables(prefix, "");
        lines[0].field = bad.into();
        assert!(db.map(&lines).await.is_err(), "{bad:?} was not refused");
    }
    assert_eq!(listed(&mut raw, &plan).await, before);

    // 3. The owner signs readable names: renamed keeping every row, resumed from the bookmark.
    db.map(&tables(prefix, "")).await.unwrap();
    let history = format!("{prefix}assets_history");
    assert_eq!(
        count(&mut raw, &history, "").await,
        assets,
        "every row kept"
    );
    let through = deliver_named(&mut db, &log, None, evidence[3..].to_vec())
        .await
        .unwrap();
    assert_eq!(through.get(), 5);
    let after = listed(&mut raw, &plan).await;
    for gone in [&own_assets, &own_current] {
        assert!(!after.contains(gone), "{gone} still there: {after:?}");
    }
    for name in tables(prefix, "") {
        assert!(
            after.contains(&name.field),
            "{} missing: {after:?}",
            name.field
        );
    }
    assert!(count(&mut raw, &history, "").await >= assets);
    assert!(count(&mut raw, &readable, "").await > 0);
    assert_eq!(
        count(&mut raw, base, "").await,
        5,
        "nothing lost or doubled"
    );
    let parts = format!("{prefix}parts_history");
    assert_eq!(
        count(&mut raw, &parts, " WHERE id='dangling'").await,
        1,
        "kept"
    );
    let (items, _) = db
        .arrived(std::num::NonZeroUsize::new(5).unwrap(), None)
        .await
        .unwrap();
    assert!(
        items
            .iter()
            .any(|i| i.place == "foreign keys" && i.text.contains(&format!("{parts}.parent"))),
        "the breaking row was not reported: {items:?}"
    );

    // 4. The keys hold for new rows: an id the identity table never had is refused.
    let genesis = log.genesis().to_string();
    let refused = raw
        .statement(&format!("INSERT INTO {parts} (log,id,version,edition,valid_from,valid_to,signature,parent,child) VALUES ('{genesis}','never','v9','e9',9,NULL,'s',NULL,NULL)"))
        .await;
    assert!(refused.is_err(), "a row with no identity was kept");
    if base_type(&plan.types["short_text"]) == base_type(&plan.types["identity_log"]) {
        raw.statement(&format!(
            "INSERT INTO {prefix}parts_ids (log,id) VALUES ('{genesis}','fresh')"
        ))
        .await
        .unwrap();
        let refused = raw
            .statement(&format!("INSERT INTO {parts} (log,id,version,edition,valid_from,valid_to,signature,parent,child) VALUES ('{genesis}','fresh','v9','e9',9,NULL,'s','nobody-new',NULL)"))
            .await;
        assert!(refused.is_err(), "a reference to no asset was kept");
    }

    // 5. A restart under the same contract changes nothing; the same rows again change nothing.
    let mut again = open(settings.clone()).await;
    again.map(&tables(prefix, "")).await.unwrap();
    let rows = count(&mut raw, &history, "").await;
    deliver_named(&mut again, &log, None, evidence.clone())
        .await
        .unwrap();
    assert_eq!(count(&mut raw, &history, "").await, rows);
    assert_eq!(count(&mut raw, base, "").await, 5);

    // 6. A second contract in the same database: its suffixed names keep it apart.
    let mut other = settings.clone();
    let second = format!("{base}b");
    other.values.insert("table".into(), second.clone());
    let mut b = open(other).await;
    b.map(&tables(prefix, "_0f1e2d3c")).await.unwrap();
    deliver_named(&mut b, &log, None, evidence.clone())
        .await
        .unwrap();
    assert!(count(&mut raw, &format!("{prefix}assets_history_0f1e2d3c"), "").await > 0);
    assert_eq!(
        count(&mut raw, &history, "").await,
        rows,
        "the first output's rows unchanged"
    );
    eprintln!(
        "names walk: {own_assets} -> {history} ({assets} rows kept), resumed 3 -> 5, history keys enforced, breaking row reported and kept, second contract beside it"
    );
}

/// A real server named by an environment variable as space-separated `key=value` settings
/// (`host=127.0.0.1 port=3306 database=kyubi tls=disabled username=kyubi password=...`); the
/// `username` and `password` go in as credentials. None when the variable is not set.
///
/// # Panics
/// The variable is set but a pair has no `=`.
#[must_use]
pub fn from_env(
    variable: &str,
    documents: &Documents<'_>,
) -> Option<(SetupDraft, CredentialValues)> {
    let text = std::env::var(variable).ok()?;
    let mut settings = documents.declaration().unwrap().initial_draft().unwrap();
    let mut credentials = CredentialValues::new();
    for pair in text.split_whitespace() {
        let (key, value) = pair.split_once('=').expect("key=value");
        if ["username", "password"].contains(&key) {
            credentials.insert(
                key.into(),
                kyubi_credentials::SecretValue::new(
                    value.into(),
                    std::num::NonZeroUsize::new(256).unwrap(),
                )
                .unwrap(),
            );
        } else {
            settings.values.insert(key.into(), value.into());
        }
    }
    Some((settings, credentials))
}
