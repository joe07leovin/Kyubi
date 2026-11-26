//! Read side of the provisioned site ontology. Queries share the provisioner's evidence
//! and licence-admitted index. A read transaction never creates or modifies a site.
use anyhow::Result;
use rusqlite::{Connection, OpenFlags, params};
use std::path::PathBuf;

/// Location captured from the selected dictionary at configuration load.
#[derive(Debug, Clone)]
pub struct Vocabulary(PathBuf);

/// A term returned by an indexed vocabulary lookup.
#[derive(Debug, serde::Serialize)]
pub struct Term {
    /// Stable site name.
    pub name: String,
    /// Display label from the source.
    pub label: String,
    /// ONT axis.
    pub axis: String,
    /// Number of matching site tag fields.
    pub hits: i64,
}

fn read_term(row: &rusqlite::Row<'_>) -> rusqlite::Result<Term> {
    Ok(Term {
        name: row.get(0)?,
        label: row.get(1)?,
        axis: row.get(2)?,
        hits: row.get(3)?,
    })
}

impl Vocabulary {
    /// Capture an installed index, or retain legacy dictionary-only operation.
    pub fn open(path: PathBuf) -> Result<Option<Self>> {
        match path.symlink_metadata() {
            Ok(meta) => anyhow::ensure!(meta.is_file(), "site ontology must be a regular file"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        }
        let site = Self(path);
        site.connection()?
            .prepare("SELECT identity FROM vocabulary LIMIT 0")?;
        Ok(Some(site))
    }

    fn connection(&self) -> Result<Connection> {
        let conn = Connection::open_with_flags(
            &self.0,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
        Ok(conn)
    }

    /// With no prefix, return evidenced terms only. A prefix also searches dormant terms.
    pub fn terms(&self, prefix: &str, axis: Option<&str>, limit: usize) -> Result<Vec<Term>> {
        let conn = self.connection()?;
        let word = prefix
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if !prefix.is_empty() && word.is_empty() {
            return Ok(Vec::new());
        }
        let from = if word.is_empty() {
            "FROM hits h JOIN vocabulary v USING(identity)"
        } else {
            "FROM vocabulary v LEFT JOIN hits h USING(identity) WHERE v.identity IN
             (SELECT identity FROM spelling WHERE word>=?1 AND word<?2)"
        };
        let and = if word.is_empty() { "WHERE" } else { "AND" };
        let sql = format!(
            "SELECT v.name,v.label,v.axis,coalesce(h.hits,0) {from} {and} (?3 IS NULL OR v.axis=?3)
                           ORDER BY 4 DESC,v.label,v.identity LIMIT ?4"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params![
                word,
                format!("{word}{}", char::MAX),
                axis,
                i64::try_from(limit)?
            ],
            read_term,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Vocabulary for an Ask question. Resolve its own words first, then fill the
    /// remaining context with evidence-ranked site terms. No reading values enter Ask.
    pub fn for_question(&self, question: &str, limit: usize) -> Result<Vec<Term>> {
        let conn = self.connection()?;
        let words: Vec<_> = question
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .take(limit)
            .map(str::to_lowercase)
            .collect();
        let mut phrases = std::collections::BTreeSet::new();
        for start in 0..words.len() {
            for end in start + 1..=words.len() {
                phrases.insert(words[start..end].join(" "));
            }
        }
        let mut exact = conn.prepare(
            "SELECT v.name,v.label,v.axis,coalesce(h.hits,0)
             FROM spelling s JOIN vocabulary v USING(identity) LEFT JOIN hits h USING(identity)
             WHERE s.word IN (SELECT value FROM json_each(?))
             GROUP BY v.identity ORDER BY 4 DESC,max(length(s.word)) DESC,v.label,v.identity LIMIT ?")?;
        let mut terms = exact
            .query_map(
                params![serde_json::to_string(&phrases)?, i64::try_from(limit)?],
                read_term,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for term in self.terms("", None, limit)? {
            if terms.len() >= limit {
                break;
            }
            if !terms
                .iter()
                .any(|t| t.name == term.name && t.axis == term.axis)
            {
                terms.push(term);
            }
        }
        terms.sort_by_key(|term| std::cmp::Reverse(term.hits));
        terms.truncate(limit);
        Ok(terms)
    }

    /// Source-declared broader classes of this exact site kind, preserving multiple parents.
    pub fn broader(&self, name: &str, limit: usize) -> Result<Vec<String>> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare(
            "SELECT DISTINCT coalesce(parent.label, b.value) AS label FROM vocabulary v
             JOIN json_each(v.payload,'$.broader') b
             LEFT JOIN vocabulary parent ON parent.identity=json_array(json_extract(v.payload,'$.source'),b.value)
             WHERE v.name=? AND v.axis='equipment_classes' ORDER BY label LIMIT ?")?;
        let rows = stmt.query_map(params![name, i64::try_from(limit)?], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The same unmatched and ambiguous tag inbox as site setup, in a consistent snapshot.
    pub fn proposals(&self, limit: usize) -> Result<(u64, Vec<(String, String)>)> {
        let mut conn = self.connection()?;
        let tx = conn.transaction()?;
        let total: i64 = tx.query_row("SELECT count(*) FROM proposal", [], |r| r.get(0))?;
        let mut stmt = tx.prepare("SELECT tag,axis FROM proposal ORDER BY tag,axis LIMIT ?")?;
        let items = stmt
            .query_map([i64::try_from(limit)?], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok((total.try_into()?, items))
    }
}
