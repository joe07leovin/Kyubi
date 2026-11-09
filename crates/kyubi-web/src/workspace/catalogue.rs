use kyubi_core::mapping_workspace::{MappingWorkspace, SignalKey};
use rusqlite::{Connection, params, params_from_iter};
use serde_json::{Value, json};

pub(super) struct Catalogue {
    db: Connection,
    budget: usize,
    len: usize,
}
impl Catalogue {
    pub(super) fn new(budget: usize) -> Result<Self, String> {
        let db = Connection::open_in_memory().map_err(|e| e.to_string())?;
        let page_size: i64 = db
            .query_row("PRAGMA page_size", [], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        let page_budget = i64::try_from(budget)
            .map_err(|_| "Catalogue budget cannot be represented by SQLite")?
            / page_size;
        if page_budget == 0 {
            return Err("Catalogue budget cannot hold one SQLite page".into());
        }
        db.pragma_update(None, "max_page_count", page_budget)
            .map_err(|e| e.to_string())?;
        db.execute_batch("CREATE TABLE tags(id INTEGER PRIMARY KEY, source TEXT, address TEXT, name TEXT, equipment TEXT, site TEXT, area TEXT, unit TEXT, collect TEXT, mapping TEXT, data TEXT); CREATE INDEX source_idx ON tags(source); CREATE INDEX equipment_idx ON tags(equipment); CREATE VIRTUAL TABLE search USING fts5(name,equipment,address);").map_err(|e|e.to_string())?;
        Ok(Self { db, budget, len: 0 })
    }
    pub(super) fn len(&self) -> usize {
        self.len
    }
    pub(super) fn replace(&mut self, draft: &MappingWorkspace) -> Result<(), String> {
        let tx = self.db.transaction().map_err(|e| e.to_string())?;
        let mut size = 0usize;
        let mut count = 0usize;
        tx.execute_batch("DELETE FROM tags; DELETE FROM search;")
            .map_err(|e| e.to_string())?;
        for entry in draft.review().entries() {
            let row = &entry.row;
            let key = SignalKey::of_row(row).map_err(|e| e.to_string())?;
            let collect = if draft.is_collected(&key) {
                "on"
            } else {
                "off"
            };
            let mapping = format!("{:?}", entry.status());
            let name = if !row.signal.is_empty() {
                &row.signal
            } else if !row.display_name.is_empty() {
                &row.display_name
            } else {
                &row.address
            };
            let data=json!({"source":row.device,"address":row.address,"name":name,"equipment":row.equipment,"site":row.site,"area":row.area,"unit":row.unit,"uom":row.uom,"mapping":mapping,"collect":collect,"class":row.cell("equipment_class"),"measure":row.cell("signal_property"),"batch_role":row.cell("batch_role")}).to_string();
            size = size
                .checked_add(data.len())
                .ok_or("Catalogue size overflow")?;
            if size > self.budget {
                return Err("Catalogue exceeds configured admission budget; increase the web catalogue budget or narrow discovery. Previous index is preserved.".into());
            }
            tx.execute("INSERT INTO tags(source,address,name,equipment,site,area,unit,collect,mapping,data) VALUES(?,?,?,?,?,?,?,?,?,?)",params![row.device,row.address,name,row.equipment,row.site,row.area,row.unit,collect,mapping,data]).map_err(|e|e.to_string())?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO search(rowid,name,equipment,address) VALUES(?,?,?,?)",
                params![id, name, row.equipment, row.address],
            )
            .map_err(|e| e.to_string())?;
            count += 1;
        }
        tx.commit().map_err(|e| e.to_string())?;
        self.len = count;
        Ok(())
    }
    pub(super) fn query(
        &self,
        query: &str,
        offset: u64,
        limit: usize,
        revision: u64,
        source: Option<&str>,
    ) -> Result<Value, String> {
        // Version-one bounded conjunctions. Values are always bound parameters.
        // Extended boolean grammar is deliberately not advertised until implemented.
        let tokens = tokenize(query)?;
        let mut clauses = Vec::new();
        let mut values = Vec::new();
        if let Some(source) = source {
            clauses.push("source = ? COLLATE BINARY".to_owned());
            values.push(source.to_owned());
        }
        for token in tokens {
            if token == "AND" {
                continue;
            }
            if matches!(token.as_str(), "OR" | "NOT") || token.contains(['(', ')']) {
                return Err("This first query version supports text and AND field filters; OR/NOT/grouping are not available yet.".into());
            }
            if let Some((field, value)) = token.split_once(':') {
                let column = match field {
                    "source" => "source",
                    "name" => "name",
                    "equipment" => "equipment",
                    "site" => "site",
                    "area" => "area",
                    "unit" => "unit",
                    "collect" => "collect",
                    "mapping" => "mapping",
                    _ => {
                        return Err(format!(
                            "Unknown field '{field}'. Use source, name, equipment, site, area, unit, collect or mapping."
                        ));
                    }
                };
                if value.is_empty() {
                    return Err(format!("Enter a value after {field}:"));
                }
                clauses.push(format!("{column} = ? COLLATE NOCASE"));
                values.push(value.to_owned());
            } else {
                clauses.push("id IN (SELECT rowid FROM search WHERE search MATCH ?)".into());
                values.push(format!("\"{}\"*", token.replace('"', "\"\"")));
            }
        }
        let condition = if clauses.is_empty() {
            "1".into()
        } else {
            clauses.join(" AND ")
        };
        let total: i64 = self
            .db
            .query_row(
                &format!("SELECT COUNT(*) FROM tags WHERE {condition}"),
                params_from_iter(&values),
                |row| row.get(0),
            )
            .map_err(|_| "Cannot evaluate this catalogue query")?;
        let mut parameters: Vec<rusqlite::types::Value> =
            values.into_iter().map(Into::into).collect();
        parameters.push(
            i64::try_from(limit)
                .map_err(|_| "Page budget exceeds SQLite integer range")?
                .into(),
        );
        parameters.push(
            i64::try_from(offset)
                .map_err(|_| "Invalid page offset")?
                .into(),
        );
        let mut statement = self
            .db
            .prepare(&format!(
                "SELECT data FROM tags WHERE {condition} ORDER BY source,address LIMIT ? OFFSET ?"
            ))
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map(params_from_iter(parameters), |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let records = rows
            .map(|row| {
                serde_json::from_str::<Value>(&row.map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(
            json!({"records":records,"total":total,"offset":offset,"pageSize":limit,"revision":revision,"queryVersion":1,"indexed":true,"scope":"Retained or discovered catalogue metadata; not live values or WAL history."}),
        )
    }
}
fn tokenize(query: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut quoted = false;
    for character in query.chars() {
        match character {
            '"' => quoted = !quoted,
            c if c.is_control() => return Err("Query cannot contain control characters".into()),
            c if c.is_whitespace() && !quoted => {
                if !token.is_empty() {
                    tokens.push(std::mem::take(&mut token));
                }
            }
            c => token.push(c),
        }
    }
    if quoted {
        return Err("Close the quoted query value".into());
    }
    if !token.is_empty() {
        tokens.push(token);
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests;
