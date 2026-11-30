//! One walk for every SQL package against its real server: a site-owned database (a reviewed
//! site layout with `existing = true`), where Kyubi never makes a table. Opened before the site
//! made them, the output refuses, naming every table it writes that is missing (the evidence
//! table and each of its format's tables) and the statements that make them; nothing is made.
//! The site runs exactly those statements (the documented set-up, e.g.
//! docs/tutorials/adapter-native-postgres.md "A site-owned database"); the output then opens and
//! writes. EXAMPLE data only.
use crate::{Connect, Database, Documents, deliver, profile::Planned};
use kyubi_adapter_contract::connection_setup::SetupDraft;
use kyubi_core::{Envelope, LogId};
use kyubi_credentials::CredentialValues;

/// What the walk saw: the tables the refusal named, and the rows each written table then holds.
#[derive(Debug)]
pub struct Walked {
    /// Every table the refusal named missing, in the order it named them.
    pub missing: Vec<String>,
    /// Each table the output writes, with its rows after the records were delivered.
    pub rows: Vec<(String, u64)>,
}

/// The step's value, or the walk stops saying which step failed.
fn step<T, E: std::fmt::Display>(result: Result<T, E>, what: &str) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{what}: {error}"),
    }
}

async fn open<D: Connect>(
    documents: &Documents<'_>,
    settings: &SetupDraft,
    credentials: &CredentialValues,
    log: &LogId,
) -> Planned<D> {
    let plan = step(
        documents
            .sql_plan()
            .and_then(|p| p.ok_or("no SQL plan".into())),
        "the SQL plan",
    );
    let (driver, _) = step(
        D::connect_profile(settings, credentials, &plan).await,
        "connect",
    );
    let mut writer = step(crate::writer(documents, settings), "the writer");
    writer.open(log.clone());
    // The shipped rows-only layout, its tables the site's own.
    let mut layout = step(
        crate::layout::Layout::parse(include_str!("../layouts/default.toml")),
        "the rows-only layout",
    );
    layout.existing = true;
    let base = settings.values.get("table").map_or("", String::as_str);
    step(
        Planned::with_layout(driver, plan, layout, base, writer),
        "the site-owned output",
    )
}

/// Walks a site-owned database on table `settings["table"]` of a server that holds none of its
/// tables yet, delivering `envelopes` (of `log`) once the set-up made them.
///
/// # Panics
/// A step does not go as the walk says.
pub async fn walk<D: Connect>(
    documents: &Documents<'_>,
    settings: &SetupDraft,
    credentials: &CredentialValues,
    log: &LogId,
    envelopes: Vec<Envelope>,
) -> Walked {
    let mut db = open::<D>(documents, settings, credentials, log).await;
    let written: Vec<String> = settings
        .values
        .get("table")
        .cloned()
        .into_iter()
        .chain(db.format_tables())
        .collect();
    let refused = match db.prepare().await {
        Ok(()) => panic!("a site-owned database without its tables opened"),
        Err(error) => error.to_string(),
    };
    let Some((named, make)) = refused.split_once("Make them with: ") else {
        panic!("no set-up statements: {refused}");
    };
    let missing: Vec<String> = named
        .split([' ', ',', ':'])
        .filter(|word| written.iter().any(|t| t == word))
        .map(str::to_owned)
        .collect();
    for table in &written {
        assert!(missing.contains(table), "{table} is not named: {refused}");
    }
    let plan = step(
        documents
            .sql_plan()
            .and_then(|p| p.ok_or("no SQL plan".into())),
        "the SQL plan",
    );
    let (mut raw, _) = step(
        D::connect_profile(settings, credentials, &plan).await,
        "connect",
    );
    // Refused before anything: no table was made on the site's database.
    for table in &written {
        assert!(
            raw.scalar(&format!("SELECT COUNT(*) FROM {table}"))
                .await
                .is_err(),
            "{table} was made by Kyubi"
        );
    }
    // The site's set-up: exactly the statements the refusal names.
    for statement in make.split("; ") {
        step(raw.statement(statement).await, statement);
    }
    let mut db = open::<D>(documents, settings, credentials, log).await;
    step(db.prepare().await, "open after the set-up");
    step(deliver(&mut db, log, envelopes).await, "deliver");
    let mut rows = Vec::new();
    for table in written {
        let count = step(
            raw.scalar(&format!("SELECT COUNT(*) FROM {table}")).await,
            &table,
        )
        .unwrap_or_default();
        rows.push((table, step(count.trim().parse::<u64>(), "a row count")));
    }
    Walked { missing, rows }
}
