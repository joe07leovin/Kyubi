//! The workbook role: Excel workbooks for the mapping and workspace commands (`mapping export
//! --format xlsx`, `mapping import x.xlsx`, `export`, `import`). It adds no command of its own; it
//! gives the base's format port the Excel reader and writer.
//!
//! A workbook from outside is untrusted: its file (a zip of XML parts) is opened in a confined
//! child of this program (kyubi-sandbox: no network, bounded memory, time and output), which
//! hands back only the sheets' cells; the schema then reads those here.

use std::sync::Arc;

use kyubi_context::ports::WorkbookFormat;
use kyubi_role_interface::Role;

/// The workbook role.
#[derive(Debug, Default)]
pub struct Workbook;

impl Role for Workbook {
    fn name(&self) -> &str {
        "workbook"
    }
    fn formats(&self) -> Vec<Arc<dyn WorkbookFormat>> {
        vec![Arc::new(ConfinedWorkbook)]
    }
}

/// The task a confined child of this program runs to open a workbook file.
pub const OPEN_WORKBOOK: &str = "open-workbook";

/// Excel workbooks whose files are opened in a confined child process.
#[derive(Debug, Default)]
pub struct ConfinedWorkbook;

impl WorkbookFormat for ConfinedWorkbook {
    fn extension(&self) -> &str {
        kyubi_mapping_xlsx::ExcelWorkbook.extension()
    }

    fn read(
        &self,
        schema: &kyubi_context::mapping_schema::MappingSchema,
        bytes: &[u8],
    ) -> Result<kyubi_context::mapping_workbook::WorkbookData, kyubi_context::ports::WorkbookError>
    {
        let refused = |e: &dyn std::fmt::Display| {
            kyubi_context::ports::WorkbookError::from(
                kyubi_mapping_xlsx::MappingXlsxError::NotWorkbook(e.to_string()),
            )
        };
        let program = std::env::current_exe().map_err(|e| refused(&e))?;
        let limits = kyubi_sandbox::Limits::shipped().map_err(|e| refused(&e))?;
        let sheets =
            kyubi_sandbox::run(&program, OPEN_WORKBOOK, bytes, limits).map_err(|e| refused(&e))?;
        let sheets = kyubi_mapping_xlsx::sheets::Sheets::from_bytes(&sheets)?;
        Ok(kyubi_mapping_xlsx::read_workbook_sheets(schema, sheets)?)
    }

    fn write(
        &self,
        schema: &kyubi_context::mapping_schema::MappingSchema,
        data: &kyubi_context::mapping_workbook::WorkbookData,
        allowed: &kyubi_context::mapping_workbook::AllowedValues,
        policy: kyubi_adapter_contract::configuration::PresentationPolicy,
    ) -> Result<Vec<u8>, kyubi_context::ports::WorkbookError> {
        kyubi_mapping_xlsx::ExcelWorkbook.write(schema, data, allowed, policy)
    }
}

/// The confined child's side: when this program was started to open a workbook, do it and
/// return the exit code; `None` when it was started for anything else.
pub fn confined_child(args: &[std::ffi::OsString]) -> Option<i32> {
    if args.get(1).and_then(|a| a.to_str()) != Some(kyubi_sandbox::CHILD_ARGUMENT)
        || args.get(2).and_then(|a| a.to_str()) != Some(OPEN_WORKBOOK)
    {
        return None;
    }
    let limits = match kyubi_sandbox::Limits::shipped() {
        Ok(limits) => limits,
        Err(e) => {
            eprintln!("{e}");
            return Some(3);
        }
    };
    Some(kyubi_sandbox::child(limits, |bytes| {
        kyubi_mapping_xlsx::sheets::Sheets::open(bytes)
            .map(|sheets| sheets.to_bytes())
            .map_err(|e| match e {
                kyubi_mapping_xlsx::MappingXlsxError::NotWorkbook(detail) => detail,
                other => other.to_string(),
            })
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_brings_the_excel_format() {
        let formats = Workbook.formats();
        assert_eq!(
            formats.iter().map(|f| f.extension()).collect::<Vec<_>>(),
            ["xlsx"]
        );
        assert!(Workbook.commands().is_empty());
    }
}
