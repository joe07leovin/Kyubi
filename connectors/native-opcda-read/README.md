# OPC DA readings (Windows)

Reads a classic OPC DA 2.05/3.0 server through COM, locally or on another computer through
DCOM, without changing anything: the package creates the server, browses its address space
flat (IOPCBrowseServerAddressSpace), adds the chosen items to one inactive-to-active group the
server keeps updated at `update_ms`, and reads them from the server's cache (IOPCSyncIO::Read);
the write method is never bound. Interface identifiers and layouts are from the OPC Foundation's
published DA 2.05 specification; no vendor SDK.

A point is `ItemID:TYPE` (BOOL, I1, I2, I4, I8, UI1, UI2, UI4, UI8, R4, R8, STRING). The
server's quality becomes the reading's quality (good, uncertain, bad, with its bits kept), its
timestamp the source time.

DCOM is checked and said in plain words, never worked around: access denied (the account is
not in the server's launch and access permissions, dcomcnfg), the server not registered on that
computer, the computer not reachable (firewall: TCP 135 and DCOM's dynamic ports). Windows
only: elsewhere the package says so and reads nothing.
