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
