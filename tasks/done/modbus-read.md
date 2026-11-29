# Modbus read, and the core reads after it
Status: BUILDING (reviewer for the owner 2026-11-24, milestone 1; design docs/designs/core-reads.md)

Branch: main-work/modbus-read, from origin/main. Never push to main.

## Asked
(1) native-modbus-read: Modbus TCP and RTU through a gateway; holding/input registers, coils,
discrete inputs; many units per gateway; polling groups, bounded rates, batch reads; limits
from settings; read-only by construction. (2) Register maps as data, device-profile packs.
(3) Register-map import in the document engine (CSV/Excel/PDF tables). (4) Guided discovery.
(5) Installer coverage test (Modbus, OPC UA, MQTT/Sparkplug, S7, EtherNet/IP, OPC DA, SQL).
Then: identity (FC 43/14) and shape fingerprints, physics verification packs, map export;
SCADA/HMI project reader; map cross-check; S7, CIP and OPC DA read adapters.

## Result
| Part | Commit | What |
|---|---|---|
| 1 package | 85c866e4 | native-modbus-read: TCP and RTU-over-TCP, functions 1-4 only, batches, polling groups, limits in policy.toml; in-process simulator tests, installed contract, wire probe (simulate.py) |
| 2 maps, identity, physics | 40b42cd4 | kyubi-register-map: packs as strict TOML, choose() by identity or model register, shape fingerprints and type/order proposals, physics checks as data (context/register-maps/physics.toml); EXAMPLE meter and drive packs; `the_physics_proves_a_right_meter_map_and_finds_a_wrong_one` |
| 1+4 identity, probe | 953f2159 | Browse with a probe: FC 43/14 identity, bounded rounds, browse names with values; `identity_first_then_a_bounded_probe_reports_what_it_saw` |
| 3 import | 138da0b4 | kyubi-documents registers: CSV/text tables and manual PDF rows to register findings (row as evidence); proposed_pack; kind registers |
| 5 coverage | (this commit) | packaging/must-ship.toml; `package_adapters.py --coverage`; bundle's last line; `test_the_bundle_reports_which_must_ship_read_adapters_are_missing` (S7, EtherNet/IP, OPC DA missing) |
| cross-check | c2d9bf62 | physics.toml ranges per unit; `cross_check`: values outside the unit's range, not numbers, or unnamed by meanings; `observed_values_that_contradict_a_claimed_type_scale_or_unit_are_flagged` |
| SCADA reader | 39c42498 | kyubi-documents scada: Ignition, FUXA, JSON tag lists, WinCC, any tag table (config/scada-profiles.toml); kind scada |
| physics in kyubi-expr | 4bea25a9 | checks are rules-language formulas evaluated by kyubi-expr; the crate supplies inputs and records verdicts |
| Excel | 24152400 | .xlsx/.xls/.ods through calamine in a kyubi-sandbox child, sheets/rows/cells bounded |
| Map ops | 029380f5 | LookQuery::RegisterMap; registers.confirm/change/decline/keep-pack through review and apply, sealed (RegisterDecision, RegisterPackKept) |
| S7 | (this commit) | native-s7-read: S7comm Read Var only; DB/M/I/Q; symbols from TIA tag tables; PUT/GET off, optimized DBs, S7comm-plus only explained; in-process and Python simulators, installed contract |
| EtherNet/IP | (this commit) | native-cip-read: RegisterSession, Read Tag in Multiple Service Packets, Unconnected Send to a slot, live tag browse (types, structures, arrays, paged); in-process and Python simulators, installed contract |
| OPC DA | (this commit) | native-opcda-read: COM/DCOM transport (raw OPC DA 2.05 vtables, write slot never bound; type-checked and clippy-clean for x86_64-pc-windows-gnu here), flat browse, a group kept updated, cache reads, quality and FILETIME kept, DCOM guided check; worker thread owns COM; tested over a fake server; elsewhere than Windows it says so. Coverage: every must-ship read ships |
| waits | | OPC DA against a real server on Windows (no Windows or OPC DA server here);  real makers' maps with licences; the engine side of discovery (turning probe names into proposals in the screens); SCADA reader, cross-check, S7, CIP, OPC DA next |
| merge | 64a9a455 | plc-reader merged: kinds registers, scada and plc kept; one registry of confined readers (workbooks, PLC programs) |
| Map values | 57a384fe | each proposal's latest reading from the readings read side; OPC DA test against a configured Windows server, skipping with its reason |
| adapter words | (this commit) | register-table header words moved to config/register-tables.toml; the map's reading matches any source by address (shared layers name no adapter) |
| affected (base origin/main, head 57a384fe) | | fmt, clippy, architecture ok; 2,788 passed; failed: the storage refusal, `shared_layers_have_no_adapter_knowledge` (fixed here), `a_bad_version_rolls_back_by_itself_with_one_alarm` (ExecutableFileBusy under load; passes on reruns), web e2e (Cypress not installed; vitest 249 passed) |
