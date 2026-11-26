# Siemens S7 readings

Reads Siemens S7-300, S7-400, S7-1200 and S7-1500 PLCs over S7comm (ISO-on-TCP, port 102)
without changing anything on them: the package builds connection setup and Read Var requests
only. Clean-room from the public descriptions of TPKT (RFC 1006), ISO 8073 COTP and the S7comm
protocol; no vendor SDK or library code.

Addresses: `DB1.DBX4.0` (bit), `DB1.DBB2` (byte), `DB1.DBW4` (word), `DB1.DBD8` (double word),
`MW10`, `MD20:REAL`, `I0.0`, `IB0`, `QW2`; a type after a colon reads the bytes as BOOL, BYTE,
WORD, INT, DWORD, DINT or REAL. A point may also be a symbol name, resolved through the setup's
symbol table (from the PLC program's TIA tag tables).

Access is detected and said in plain words, never forced: an S7-1200/1500 with PUT/GET access
off refuses the read ("permit access with PUT/GET from remote partner" in the CPU's protection
settings), an optimized data block cannot be read by address (turn off optimized block access,
or read it through the PLC's OPC UA server), a PLC that answers only S7comm-plus refuses the
connection (read it through OPC UA).
