//! PostgreSQL sealed-row destination with a data-defined SQL profile port.
use async_trait::async_trait;
use kyubi_adapter_contract::connection_setup::SetupDraft;
use kyubi_credentials::CredentialValues;
use kyubi_sink_process::Error;
use kyubi_sql_sink::{Connect, Driver, Param, Parameters, credential, failure};
pub static DOCUMENTS: kyubi_sql_sink::Documents<'static> = kyubi_sql_sink::Documents {
    sql: Some(include_str!("../../../connectors/native-postgres/sql.toml")),
    setup: include_str!("../../../connectors/native-postgres/setup.toml"),
    credentials: include_str!("../../../connectors/native-postgres/credentials.toml"),
    delivery: include_str!("../../../connectors/native-postgres/delivery.toml"),
    versions: include_str!("../../../connectors/native-postgres/versions.toml"),
    rating: include_str!("../../../connectors/native-postgres/rating.toml"),
    namespace: "postgres",
    describes: false,
    writes_lines: true,
};
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
    DOCUMENTS.manifest(path, hash, bytes)
}
/// One owned PostgreSQL client; transport ends when dropped.
pub struct Postgres {
    client: tokio_postgres::Client,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Postgres {
    fn drop(&mut self) {
        self.task.abort();
    }
}
#[async_trait]
impl Connect for Postgres {
    async fn connect(s: &SetupDraft, c: &CredentialValues) -> Result<(Self, String), Error> {
        Self::open_session(s, c, None).await
    }
    async fn connect_profile(
        s: &SetupDraft,
        c: &CredentialValues,
        plan: &kyubi_sql_sink::profile::SqlPlan,
    ) -> Result<(Self, String), Error> {
        Self::open_session(s, c, Some(&plan.version_query)).await
    }
}
impl Postgres {
    async fn open_session(
        s: &SetupDraft,
        c: &CredentialValues,
        query: Option<&str>,
    ) -> Result<(Self, String), Error> {
        let mut config = tokio_postgres::Config::new();
        config
            .host(&s.values["host"])
            .port(s.values["port"].parse().map_err(failure)?)
            .dbname(&s.values["database"])
            .user(credential(c, "username")?)
            .password(credential(c, "password")?);
        config.connect_timeout(std::time::Duration::from_millis(
            DOCUMENTS.delivery().map_err(failure)?.ack_timeout_ms.get(),
        ));
        // Anything but the two declared choices is refused, never read as "no TLS".
        if !matches!(s.values["tls"].as_str(), "required" | "disabled") {
            return Err(Error::Protocol);
        }
        let (client, task) = if s.values["tls"] == "required" {
            config.ssl_mode(tokio_postgres::config::SslMode::Require);
            let tls = native_tls::TlsConnector::new().map_err(failure)?;
            let (client, connection) = config
                .connect(postgres_native_tls::MakeTlsConnector::new(tls))
                .await
                .map_err(failure)?;
            (
                client,
                tokio::spawn(async move {
                    let _ = connection.await;
                }),
            )
        } else {
            config.ssl_mode(tokio_postgres::config::SslMode::Disable);
            let (client, connection) = config
                .connect(tokio_postgres::NoTls)
                .await
                .map_err(failure)?;
            (
                client,
                tokio::spawn(async move {
                    let _ = connection.await;
                }),
            )
        };
        let row = client
            .simple_query(query.unwrap_or("SHOW server_version"))
            .await
            .map_err(failure)?;
        let version = row
            .iter()
            .find_map(|r| {
                if let tokio_postgres::SimpleQueryMessage::Row(r) = r {
                    r.get(0)
                } else {
                    None
                }
            })
            .ok_or(Error::Protocol)?
            .to_owned();
        let version = if query.is_some() {
            version
        } else {
            version
                .split_whitespace()
                .next()
                .ok_or(Error::Protocol)?
                .to_owned()
        };
        Ok((Self { client, task }, version))
    }
}
/// The server's own answer keeps its SQLSTATE; profile data decides what it means.
fn answer(error: tokio_postgres::Error) -> Error {
    match error.as_db_error() {
        Some(db) => kyubi_sql_sink::answered(db.code().code(), db.message()),
        None => failure(error),
    }
}
/// One bound value, written in the binary form of the type the server asked for.
/// The server, not the value, decides the type; a value that does not fit is refused.
#[derive(Debug)]
struct Bound<'a>(&'a Param);
type Failure = Box<dyn std::error::Error + Sync + Send>;
impl Bound<'_> {
    fn integer(&self) -> Result<i64, Failure> {
        Ok(match self.0 {
            Param::Integer(i) => *i,
            Param::Unsigned(u) => i64::try_from(*u)?,
            Param::Bool(b) => i64::from(*b),
            Param::Text(t) => t.parse()?,
            Param::Float(_) | Param::Null | Param::Bytes(_) => {
                return Err("not an integer".into());
            }
        })
    }
}
/// PostgreSQL binary NUMERIC for an exact decimal integer (base-10000 digits).
fn numeric(text: &str, out: &mut bytes::BytesMut) -> Result<(), Failure> {
    use bytes::BufMut;
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err("not an exact integer".into());
    }
    let digits = digits.trim_start_matches('0');
    let padded = format!("{}{digits}", "0".repeat((4 - digits.len() % 4) % 4));
    let mut groups: Vec<i16> = padded
        .as_bytes()
        .chunks(4)
        .map(|c| std::str::from_utf8(c).map(str::parse::<i16>))
        .collect::<Result<Result<_, _>, _>>()??;
    let weight = i16::try_from(groups.len())? - 1;
    while groups.last() == Some(&0) {
        groups.pop();
    }
    out.put_i16(i16::try_from(groups.len())?);
    out.put_i16(if groups.is_empty() { 0 } else { weight });
    out.put_u16(if negative && !groups.is_empty() {
        0x4000
    } else {
        0
    });
    out.put_u16(0);
    for group in groups {
        out.put_i16(group);
    }
    Ok(())
}
impl tokio_postgres::types::ToSql for Bound<'_> {
    fn to_sql(
        &self,
        ty: &tokio_postgres::types::Type,
        out: &mut bytes::BytesMut,
    ) -> Result<tokio_postgres::types::IsNull, Failure> {
        use bytes::BufMut;
        use tokio_postgres::types::{IsNull, Type};
        if *self.0 == Param::Null {
            return Ok(IsNull::Yes);
        }
        match *ty {
            Type::INT2 => out.put_i16(i16::try_from(self.integer()?)?),
            Type::INT4 => out.put_i32(i32::try_from(self.integer()?)?),
            Type::INT8 => out.put_i64(self.integer()?),
            Type::FLOAT8 | Type::FLOAT4 => {
                let value = match self.0 {
                    Param::Float(f) => *f,
                    Param::Text(t) => t.parse()?,
                    #[allow(clippy::cast_precision_loss)]
                    Param::Integer(i) => *i as f64,
                    _ => return Err("not a number".into()),
                };
                if *ty == Type::FLOAT4 {
                    #[allow(clippy::cast_possible_truncation)]
                    out.put_f32(value as f32);
                } else {
                    out.put_f64(value);
                }
            }
            Type::BOOL => out.put_u8(u8::from(match self.0 {
                Param::Bool(b) => *b,
                _ => self.integer()? != 0,
            })),
            Type::NUMERIC => numeric(&self.0.text().unwrap_or_default(), out)?,
            Type::TIMESTAMP => {
                let text = self.0.text().unwrap_or_default();
                use time::format_description::BorrowedFormatItem as Item;
                // PostgreSQL's binary timestamp epoch is part of its immutable wire format.
                const EPOCH: time::OffsetDateTime = time::macros::datetime!(2000-01-01 00:00 UTC);
                const DATE: &[Item<'static>] = time::macros::format_description!(
                    "[year padding:none]-[month padding:none]-[day padding:none]"
                );
                const CLOCK: &[Item<'static>] = time::macros::format_description!(
                    "[hour padding:none]:[minute padding:none]:[second padding:none]"
                );
                const SPACE: Item<'static> = Item::StringLiteral(" ");
                const FRACTION: &[Item<'static>] =
                    time::macros::format_description!(".[subsecond digits:1+]");
                const FRACTION_ITEM: Item<'static> = Item::Compound(FRACTION);
                const TIMESTAMP: &[Item<'static>] = &[
                    Item::Compound(DATE),
                    Item::Optional(&SPACE),
                    Item::Compound(CLOCK),
                    Item::Optional(&FRACTION_ITEM),
                ];
                let text = kyubi_fs::calendar::normalized_whitespace(&text);
                let mut fields = kyubi_fs::calendar::parse_fields(&text, TIMESTAMP)
                    .ok_or("invalid timestamp")?;
                fields
                    .set_offset_hour(0)
                    .ok_or("invalid timestamp offset")?;
                let at = kyubi_fs::calendar::instant(fields).ok_or("timestamp out of range")?;
                out.put_i64(i64::try_from((at - EPOCH).whole_microseconds())?);
            }
            // Bytes go only to a bytes column, as they are; never as their text.
            Type::BYTEA => match self.0 {
                Param::Bytes(b) => out.put_slice(b),
                _ => return Err("not bytes".into()),
            },
            Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME | Type::UNKNOWN => {
                match self.0 {
                    Param::Bytes(_) => return Err("bytes are not text".into()),
                    other => out.put_slice(other.text().unwrap_or_default().as_bytes()),
                }
            }
            _ => return Err(format!("unsupported column type {ty}").into()),
        }
        Ok(IsNull::No)
    }
    fn accepts(_: &tokio_postgres::types::Type) -> bool {
        true
    }
    tokio_postgres::types::to_sql_checked!();
}
#[async_trait]
impl Parameters for Postgres {
    async fn execute_bound(&mut self, sql: &str, params: &[Param]) -> Result<(), Error> {
        let statement = self.client.prepare(sql).await.map_err(answer)?;
        let values: Vec<Bound<'_>> = params.iter().map(Bound).collect();
        let values: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = values
            .iter()
            .map(|v| v as &(dyn tokio_postgres::types::ToSql + Sync))
            .collect();
        self.client
            .execute(&statement, &values)
            .await
            .map(|_| ())
            .map_err(answer)
    }
    async fn query_bound(&mut self, sql: &str, params: &[Param]) -> Result<Option<String>, Error> {
        let statement = self.client.prepare(sql).await.map_err(answer)?;
        let values: Vec<Bound<'_>> = params.iter().map(Bound).collect();
        let values: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = values
            .iter()
            .map(|v| v as &(dyn tokio_postgres::types::ToSql + Sync))
            .collect();
        let row = self
            .client
            .query_opt(&statement, &values)
            .await
            .map_err(answer)?;
        row.map(|row| row.try_get::<_, Option<String>>(0))
            .transpose()
            .map(Option::flatten)
            .map_err(answer)
    }
}
#[async_trait]
impl Driver for Postgres {
    fn parameters(&mut self) -> Option<&mut dyn Parameters> {
        Some(self)
    }
    async fn statement(&mut self, sql: &str) -> Result<(), Error> {
        self.client.batch_execute(sql).await.map_err(answer)
    }
    async fn scalar(&mut self, sql: &str) -> Result<Option<String>, Error> {
        let rows = self.client.simple_query(sql).await.map_err(answer)?;
        Ok(rows.iter().find_map(|r| {
            if let tokio_postgres::SimpleQueryMessage::Row(r) = r {
                r.get(0).map(str::to_owned)
            } else {
                None
            }
        }))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use tokio_postgres::types::{ToSql, Type};
    fn bytes(param: Param, ty: Type) -> Vec<u8> {
        let mut out = bytes::BytesMut::new();
        Bound(&param).to_sql(&ty, &mut out).unwrap();
        out.to_vec()
    }
    #[test]
    fn bound_values_take_the_server_type_exactly() {
        assert_eq!(
            bytes(Param::Integer(-2), Type::INT8),
            (-2_i64).to_be_bytes()
        );
        assert_eq!(bytes(Param::Bool(true), Type::INT4), 1_i32.to_be_bytes());
        assert_eq!(bytes(Param::Text("x'\\;--".into()), Type::TEXT), b"x'\\;--");
        // 18446744073709551615 = 1844 6744 0737 0955 1615, weight 4, five digits.
        let max = bytes(Param::Unsigned(u64::MAX), Type::NUMERIC);
        assert_eq!(&max[..8], &[0, 5, 0, 4, 0, 0, 0, 0]);
        assert_eq!(&max[8..], &[7, 52, 26, 88, 2, 225, 3, 187, 6, 79]);
        // 10000 = one digit 1 at weight 1.
        assert_eq!(
            bytes(Param::Unsigned(10_000), Type::NUMERIC),
            [0, 1, 0, 1, 0, 0, 0, 0, 0, 1]
        );
        assert_eq!(bytes(Param::Unsigned(0), Type::NUMERIC), [0; 8]);
        assert_eq!(
            bytes(
                Param::Text("2000-01-01 00:00:01.500".into()),
                Type::TIMESTAMP
            ),
            1_500_000_i64.to_be_bytes()
        );
        let mut out = bytes::BytesMut::new();
        assert!(
            Bound(&Param::Unsigned(u64::MAX))
                .to_sql(&Type::INT8, &mut out)
                .is_err()
        );
        assert_eq!(
            bytes(Param::Bytes(vec![0, 0xff, b'\'']), Type::BYTEA),
            [0, 0xff, b'\'']
        );
        assert!(
            Bound(&Param::Bytes(vec![1]))
                .to_sql(&Type::TEXT, &mut out)
                .is_err()
        );
        assert!(
            Bound(&Param::Text("x".into()))
                .to_sql(&Type::BYTEA, &mut out)
                .is_err()
        );
        assert!(matches!(
            Bound(&Param::Null).to_sql(&Type::INT8, &mut out).unwrap(),
            tokio_postgres::types::IsNull::Yes
        ));
    }
    #[test]
    fn timestamp_wire_bytes_keep_epoch_precision_leaps_and_negative_times() {
        for (text, expected) in [
            ("0001-01-01 00:00:00", Some(-63082281600000000)),
            ("1899-12-31 23:59:59.999999", Some(-3155673600000001)),
            ("2000-01-01 00:00:00", Some(0)),
            ("2000-01-01 00:00:00.000001", Some(1)),
            ("+10000-01-01 00:00:00", Some(252455616000000000)),
            ("2016-12-31 23:59:60", Some(536544000000000)),
            ("bad", None),
        ] {
            let param = Param::Text(text.into());
            let mut out = bytes::BytesMut::new();
            let result = Bound(&param).to_sql(&Type::TIMESTAMP, &mut out);
            if let Some(expected) = expected {
                assert!(matches!(result.unwrap(), tokio_postgres::types::IsNull::No));
                assert_eq!(&out[..], &i64::to_be_bytes(expected), "{text}");
            } else {
                assert!(result.is_err());
                assert!(out.is_empty());
            }
        }
    }
}
