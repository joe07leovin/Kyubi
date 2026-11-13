# CX-Programmer symbol names

Read-only reader for the documented four-column tab-separated symbol export:
name, data type, address, comment, in that order.
Layout: Omron's [CX-Programmer Operation Manual W446](https://assets.omron.eu/downloads/latest/manual/en/w446_cx-programmer_operation_manual_en.pdf?v=10),
chapter 5, “Importing and Exporting Symbols”, “Information Format” (printed
pages 139–140). Clipboard column order can be customized in newer versions;
this reader supports the stated export order only and does not guess columns.

Empty addresses are reported and kept in raw evidence; unlike the programming
tool, Kyubi never auto-assigns one. Names, types and comments remain literal;
unit, scaling, sort and program origin are absent in this layout. Extra columns
are retained in original evidence, not interpreted. UTF-8 text only.

`sample.tsv` and the empty `vanished.tsv` are synthetic fixtures written by us
from that documented order, never copied from a vendor project. The unchanged
shared names suite exercises the installed executable's Browse path.

Follow [the file intake guide](../../docs/tutorials/021-names-from-files.md).
