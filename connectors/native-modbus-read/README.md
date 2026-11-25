# Modbus readings

Reads Modbus TCP devices, and Modbus RTU devices through a transparent TCP gateway, without
changing anything on them: the package builds read requests only (functions 1, 2, 3 and 4:
coils, discrete inputs, holding and input registers). Clean-room, from the public Modbus
Application Protocol Specification 1.1b3 and Modbus Messaging on TCP/IP 1.0b; no vendor SDK or
library code.

A point is `unit/table/register/type[/order]`: `1/holding/100/float32/CDAB` is unit 1, holding
register 100 (zero-based protocol address), a 32-bit float with its words swapped. Types: bool
(coils and discrete inputs), bit0..bit15 (one bit of a register), int16, uint16, int32, uint32,
int64, uint64, float32, float64, stringN (N registers of text). Orders: ABCD (big-endian, the
default), CDAB (word swap), BADC (byte swap), DCBA. Many unit IDs share one gateway.

Points of one unit and table are read in batches (at most `max_registers` registers or
`max_bits` bits per request, gaps up to `merge_gap` read through); polling groups read their
points no faster than their `every_ms` (never below `min_group_ms`). All limits are in
policy.toml. The raw value is sealed exactly; scale, offset, unit, name and value meanings come
from the register map (document engine), never from the wire.
