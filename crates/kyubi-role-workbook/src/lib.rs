//! The workbook role: Excel workbooks for the mapping and workspace commands (`mapping export
//! --format xlsx`, `mapping import x.xlsx`, `export`, `import`). It adds no command of its own; it
//! gives the base's format port the Excel reader and writer.

use std::sync::Arc;

use kyubi_base::role::Role;
use kyubi_context::ports::WorkbookFormat;

/// The workbook role.
#[derive(Debug, Default)]
pub struct Workbook;

impl Role for Workbook {
    fn name(&self) -> &str {
        "workbook"
    }
    fn formats(&self) -> Vec<Arc<dyn WorkbookFormat>> {
        vec![Arc::new(kyubi_mapping_xlsx::ExcelWorkbook)]
    }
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
