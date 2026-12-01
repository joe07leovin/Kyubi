//! The thesaurus carried by the format (docs/designs/output-tables.md, "Measures by number"),
//! run on a real SQL engine through the output's own statements: every new reading row holds its
//! measure's number and label, each label the target does not hold yet is one row of the labels
//! table dated by its sealed time, two hosts never give two labels one number, and hostile label
//! text is data.
use super::*;
use kyubi_clr::measures::Measured;
use kyubi_clr::seal::Typed;
use kyubi_context_contract::{ConceptLabel, LabelSource};
use std::path::Path;

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// One host's session on the shared database file.
struct Sqlite(rusqlite::Connection);

fn values(params: &[Param]) -> Result<Vec<rusqlite::types::Value>, Error> {
    use rusqlite::types::Value;
    params
        .iter()
        .map(|p| {
            Ok(match p {
                Param::Null => Value::Null,
                Param::Bool(b) => Value::Integer(i64::from(*b)),
                Param::Integer(n) => Value::Integer(*n),
                Param::Unsigned(n) => Value::Integer(
                    i64::try_from(*n).map_err(|_| Error::Detail("too large".into()))?,
                ),
                Param::Float(f) => Value::Real(*f),
                Param::Text(t) => Value::Text(t.clone()),
                Param::Bytes(b) => Value::Blob(b.clone()),
            })
        })
        .collect()
}

fn failed(e: rusqlite::Error) -> Error {
    Error::Detail(e.to_string())
}

#[async_trait]
impl Driver for Sqlite {
    fn parameters(&mut self) -> Option<&mut dyn crate::Parameters> {
        Some(self)
    }
    async fn statement(&mut self, sql: &str) -> Result<(), Error> {
        self.0.execute_batch(sql).map_err(failed)
    }
    async fn scalar(&mut self, sql: &str) -> Result<Option<String>, Error> {
        crate::Parameters::query_bound(self, sql, &[]).await
    }
}

#[async_trait]
impl crate::Parameters for Sqlite {
    async fn execute_bound(&mut self, sql: &str, params: &[Param]) -> Result<(), Error> {
        self.0
            .execute(sql, rusqlite::params_from_iter(values(params)?))
            .map(|_| ())
            .map_err(failed)
    }
    async fn query_bound(&mut self, sql: &str, params: &[Param]) -> Result<Option<String>, Error> {
        use rusqlite::{OptionalExtension as _, types::ValueRef};
        self.0
            .query_row(sql, rusqlite::params_from_iter(values(params)?), |row| {
                Ok(match row.get_ref(0)? {
                    ValueRef::Null => None,
                    ValueRef::Integer(n) => Some(n.to_string()),
                    ValueRef::Real(f) => Some(f.to_string()),
                    ValueRef::Text(t) | ValueRef::Blob(t) => {
                        Some(String::from_utf8_lossy(t).into_owned())
                    }
                })
            })
            .optional()
            .map(Option::flatten)
            .map_err(failed)
    }
}

/// (Test code, marked so as the adapter-boundary scan reads this file on its own.) The
/// PostgreSQL profile on SQLite: its statements as they are, but the session settings
/// SQLite does not have.
#[cfg(test)]
fn plan() -> Outcome<SqlPlan> {
    let mut plan: SqlPlan =
        toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml"))?;
    plan.prepare.retain(|sql| !sql.starts_with("SET "));
    Ok(plan)
}

fn label(text: &str) -> Outcome<ConceptLabel> {
    Ok(ConceptLabel {
        concept: std::num::NonZeroU32::new(151).ok_or("a concept number")?,
        language: Some("pt".into()),
        text: text.into(),
        source: LabelSource::Output,
    })
}

/// One host opening its output on `file`: the fixture's channel measures 151, labelled `text`
/// since `since_ms` (its sealed label-in-force time).
async fn opened(file: &Path, text: &str, since_ms: i64) -> Outcome<Planned<Sqlite>> {
    let connection = rusqlite::Connection::open(file)?;
    let mut writer = kyubi_clr::writer::Writer::shipped("readable-row@5")?;
    writer.open(kyubi_core::testing::sample_log());
    let layout = crate::layout::Layout::parse(include_str!("../layouts/default.toml"))?;
    let mut database =
        Planned::with_layout(Sqlite(connection), plan()?, layout, "fixture", writer)?;
    database.measures(BTreeMap::from([(
        kyubi_context_contract::testing::channel().id().to_string(),
        Measured {
            label: label(text)?,
            since_ms,
        },
    )]));
    database.prepare().await?;
    Ok(database)
}

/// `n` readings of the fixture's point after its context set: the same log every time, so a
/// longer run repeats the shorter one's records exactly and adds the rest.
async fn deliver(database: &mut Planned<Sqlite>, n: i64) -> Result<(), Error> {
    let values: Vec<Typed> = (0..n).map(Typed::I64).collect();
    crate::deliver_named(
        database,
        &kyubi_core::testing::sample_log(),
        None,
        kyubi_clr::writer::matrix::readings_in_context(&values),
    )
    .await
    .map(|_| ())
}

fn column<T: rusqlite::types::FromSql>(file: &Path, sql: &str) -> Outcome<Vec<T>> {
    let db = rusqlite::Connection::open(file)?;
    let mut statement = db.prepare(sql)?;
    let out = statement
        .query_map([], |r| r.get(0))?
        .collect::<Result<Vec<T>, _>>()?;
    Ok(out)
}

/// (sequence, label, source, since) of every label row of the meaning, in number order.
fn labels(file: &Path) -> Outcome<Vec<(i64, String, String, i64)>> {
    let db = rusqlite::Connection::open(file)?;
    let mut statement = db.prepare(
        "SELECT sequence, label, source, since_ms FROM fixture_labels_v5 \
         WHERE concept = 151 AND language = 'pt' ORDER BY sequence",
    )?;
    let out = statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(out)
}

fn row(sequence: i64, text: &str, since: i64) -> (i64, String, String, i64) {
    (sequence, text.into(), "output".into(), since)
}

/// Every new reading row holds its measure's number and label; the label is one row of the
/// labels table, dated by its sealed label-in-force time (1 000 and 5 000), never by when the
/// output opened. A relabel is a new label row under the next number, readings written before
/// keep the label they were written under (never rewritten), and the same label again adds
/// nothing.
#[tokio::test]
async fn new_rows_carry_the_measure_and_each_label_is_one_row_dated_by_its_sealed_time() -> Outcome
{
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("target.db");
    let mut first = opened(&file, "Temperatura", 1_000).await?;
    deliver(&mut first, 2).await?;
    let order = "FROM fixture_readings_v5 ORDER BY CAST(position AS INTEGER)";
    assert_eq!(
        column::<i64>(&file, &format!("SELECT measure_concept {order}"))?,
        [151, 151]
    );
    assert_eq!(
        column::<String>(&file, &format!("SELECT measure_label_source {order}"))?,
        ["output", "output"]
    );
    assert_eq!(labels(&file)?, [row(1, "Temperatura", 1_000)]);
    // A relabel sealed at 5 000 and reaching the output later: the next number, dated 5 000.
    let mut second = opened(&file, "Temperatura do ar", 5_000).await?;
    deliver(&mut second, 4).await?;
    assert_eq!(
        labels(&file)?,
        [
            row(1, "Temperatura", 1_000),
            row(2, "Temperatura do ar", 5_000)
        ]
    );
    assert_eq!(
        column::<String>(&file, &format!("SELECT measure_label {order}"))?,
        [
            "Temperatura",
            "Temperatura",
            "Temperatura do ar",
            "Temperatura do ar"
        ],
        "a reading keeps the label it was written under"
    );
    // The same label again, from another open: nothing new, no date moves.
    let mut third = opened(&file, "Temperatura do ar", 5_000).await?;
    deliver(&mut third, 5).await?;
    assert_eq!(labels(&file)?.len(), 2);
    Ok(())
}

/// Two hosts open at once and both read 1 as the newest number of the meaning: each takes 2 for
/// its own label. The first to write keeps 2; the second's row is refused by the labels table's
/// key, its batch fails and nothing of it is written; it opens again, through its own
/// statements, and writes its label under 3. No label lost, no number given twice.
#[tokio::test]
async fn two_hosts_never_give_two_labels_one_number() -> Outcome {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("target.db");
    let mut start = opened(&file, "Temperatura", 1_000).await?;
    deliver(&mut start, 1).await?;
    let mut winner = opened(&file, "Temperatura do ar", 5_000).await?;
    let mut loser = opened(&file, "Temperatura media", 6_000).await?;
    deliver(&mut winner, 2).await?;
    let raced = deliver(&mut loser, 3).await;
    assert!(
        raced
            .as_ref()
            .is_err_and(|e| !matches!(e, Error::Refused { .. })),
        "the second label took number 2 too: {raced:?}"
    );
    assert_eq!(
        column::<i64>(&file, "SELECT COUNT(*) FROM fixture_readings_v5")?,
        [2],
        "the failed batch wrote nothing"
    );
    let mut again = opened(&file, "Temperatura media", 6_000).await?;
    deliver(&mut again, 3).await?;
    assert_eq!(
        labels(&file)?,
        [
            row(1, "Temperatura", 1_000),
            row(2, "Temperatura do ar", 5_000),
            row(3, "Temperatura media", 6_000)
        ]
    );
    assert_eq!(
        column::<i64>(
            &file,
            "SELECT COUNT(*) FROM (SELECT sequence FROM fixture_labels_v5 GROUP BY concept, \
             language, sequence HAVING COUNT(*) > 1)"
        )?,
        [0],
        "a number given twice"
    );
    Ok(())
}

/// A label's text is data: quotes, a statement break, a comment and a direction override are
/// written exactly, in the readings and in the labels table, and run nothing.
#[tokio::test]
async fn hostile_label_text_is_written_as_data() -> Outcome {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("target.db");
    let hostile = "x'); DROP TABLE fixture_readings_v5; -- \"\n\u{202e}";
    let mut database = opened(&file, hostile, 1_000).await?;
    deliver(&mut database, 1).await?;
    assert_eq!(labels(&file)?, [row(1, hostile, 1_000)]);
    assert_eq!(
        column::<String>(&file, "SELECT measure_label FROM fixture_readings_v5")?,
        [hostile]
    );
    Ok(())
}
