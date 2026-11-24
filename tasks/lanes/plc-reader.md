# PLC program reader
Status: BUILDING (reviewer for the owner 2026-11-24, milestone 1)

Branch: main-work/plc-reader, from origin/main. Never push to main.

## Asked
In the document engine: one generic IEC 61131-3 reader (Structured Text; LD/FBD through PLCopen
XML) and vendor export profiles as data (PLCopen TC6 XML, Siemens TIA Openness XML and SCL,
Rockwell L5X, CODESYS PLCopenXML, Beckhoff TwinCAT .TcPOU). Findings with file and line, as
evidence a person confirms: symbol table (name, type, address, comment), value meanings
(CASE/ENUM/constants), function-block instances as machine kinds, outputs and interlocks as
relationships, alarm limits and setpoints, units from comments. HMI exports' state animations
confirm value meanings. Fixtures from public sources only, licences recorded
(testdata/documents/plc/SOURCES.md). Parsing confined, bounds from settings, hostile input refused.

## Result
