# PLC program reader
Status: BUILT (L5X, TIA and OSCAT public fixtures still to find) (reviewer for the owner 2026-11-24, milestone 1)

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
| Part | Commit | What |
|---|---|---|
| fixtures | (first commit) | Beremiz first_steps, traffic light + its SVGHMI page (GPL-2.0+), TcUnit TcPOU/TcDUT/TcGVL (MIT); SOURCES.md |
| reader | 5fc9f8fe | kyubi-documents `plc`: ST line reader, LD/FBD graph, profiles as data (config/plc-profiles.toml: plcopen-tc6, twincat, rockwell-l5x, tia-openness, structured-text, svghmi); findings tag, meaning, constant, machine, relationship, limit, unit, hmi with unit and line; `confirmed_by_hmi` |
| tests | 5fc9f8fe | `plcopen_symbols_machines_constants_and_networks_with_their_lines`, `ladder_coils_are_set_and_reset_by_their_contacts_and_standard_blocks_are_not_machines`, `hmi_state_animations_confirm_what_values_mean`, `twincat_enumerations_constants_limits_and_instances`, `structured_text_case_meanings_units_limits_and_interlocks`, `l5x_and_tia_profiles_read_tags_rungs_and_members` (inline EXAMPLE), `hostile_programs_are_refused_with_a_reason_never_a_crash` (size, UTF-8, DTD, depth, findings, lines, unclosed comment/string, network cycle, binary) |
| confined | 07b56b7a | screen role reads Kind::Plc in a kyubi-sandbox child with the site's bounds; documents/plc folder; guess by XML root or extension; `a_program_is_read_in_the_confined_child_and_a_hostile_one_is_refused` |
| waits | | public L5X, TIA Openness/SCL and OSCAT samples with a recorded licence (none reachable here); their profiles ship, tested on inline EXAMPLE snippets only |
| priority (owner) | (this commit) | 1 TIA: Openness members and PLC tag tables, SCL through structured-text (`tia_plc_tag_tables_and_scl_sources`); 2 Rockwell L5X; 3 PLCopen TC6 (CODESYS: WAGO, ABB, Bosch Rexroth, Eaton) and TwinCAT; 4 Schneider Control Expert XEF; 5 Mitsubishi GX Works label and device-comment tables; 6 Omron Sysmac variable tables (programs via PLCopen) (`schneider_mitsubishi_and_omron_profiles`). Symbol tables are a new data shape (`table`: header names, delimiters, a marker column), known by their header, never by `.csv` alone |
| waits | | public TIA, L5X, XEF, GX Works and Sysmac samples with a recorded licence; 1, 2, 4, 5, 6 tested on inline EXAMPLE snippets only |
| affected (base origin/main, 112 crates, head dc9c068a) | | fmt, clippy, architecture ok; 2,742 passed, 1 failed: the storage refusal |
