# Rockwell tag readings

Reads Rockwell ControlLogix and CompactLogix tags by name over EtherNet/IP without changing
anything on them: the package registers a session and sends Read Tag (0x4C) requests, batched
in Multiple Service Packets, and Get Instance Attribute List (0x55) on the Symbol object to
browse; there is no path that builds a write. Clean-room from the public ODVA EtherNet/IP and
CIP descriptions and Rockwell's published Logix data access manual; no vendor SDK or library.

A point is a tag name: `Tank_Level`, `Program:MainProgram.Pump_Run`, `Recipe.Speed`,
`Temps[3]`. Atomic types BOOL, SINT, INT, DINT, LINT, USINT, UINT, UDINT, ULINT, REAL and
LREAL are read; a whole structure (UDT) is listed by Browse with its type and read member by
member. Browse lists the controller's tags with their types, array dimensions and whether they
are structures.

The load a poll puts on the controller is bounded in policy.toml: services per packet, the
packet's size, packets per poll; the host's poll interval sets the rate.
