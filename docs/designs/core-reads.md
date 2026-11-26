# Core read adapters (owner-approved 2026-11-24)

Missing today: read adapters for Modbus, Siemens S7, Rockwell EtherNet/IP and OPC DA (only
native-modbus-write exists). All share the existing adapter contract; meaning comes from the
PLC program reader, the SCADA/HMI project reader, device packs and physics checks.

| | Modbus | Siemens S7 | Rockwell EtherNet/IP | OPC DA (classic) |
|---|---|---|---|---|
| Package | native-modbus-read | native-s7-read | native-cip-read | native-opcda-read |
| Transport | TCP, RTU via gateway | S7comm, TCP 102 | CIP over EtherNet/IP | COM/DCOM (Windows only) |
| Reads | registers, coils, inputs; many unit ids | DB, M, I, Q; optimized DBs by symbol from TIA tag tables | live tag browse (names, types, UDTs, arrays), read by name | browse namespace, subscribe |
| Names/meaning | register maps as data; identity (FC 43/14); fingerprint; physics verification; shared map packs (opt-in, maps only) | from the PLC reader (TIA) | from the PLC itself | server item names |
| Access detection | unit ids, exceptions | PUT/GET disabled or S7comm-plus only → explain, suggest OPC UA | controller load → rate limits | DCOM security → guided check |

Rules for all: read-only by construction; poll/batch/rate limits from settings; detect allowed
access and explain it in plain words, never force; profiles and maps as data; simulators or
public fixtures in tests; Windows, Linux and macOS (OPC DA Windows only). A coverage test fails the
installer check when any core read adapter is missing. Order: Modbus, S7, EtherNet/IP, OPC DA.
