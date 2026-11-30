"""Independent reference for canonical encoding v1 (ADR 0002), the envelope
storage form, and the WAL frame, segment header and manifest (ADR 0003).

Written from the ADRs, not from the Rust code, and uses only the Python
standard library. The fixtures mirror crates/kyubi-core/tests/known_answer.rs;
keep the two in sync. See README.md in this folder.
"""
import hashlib
import struct

u8 = lambda v: bytes([v])
u64 = lambda v: struct.pack(">Q", v)
i64 = lambda v: struct.pack(">q", v)
bs = lambda b: u64(len(b)) + b
tx = lambda s: bs(s.encode())
sha = lambda b: hashlib.sha256(b).digest()
u16 = lambda v: struct.pack(">H", v)
u32 = lambda v: struct.pack(">I", v)

def crc32c(data):
    """CRC-32C (Castagnoli), reflected polynomial 0x82F63B78, bit by bit."""
    crc = 0xFFFFFFFF
    for byte in data:
        crc ^= byte
        for _ in range(8):
            crc = (crc >> 1) ^ (0x82F63B78 if crc & 1 else 0)
    return crc ^ 0xFFFFFFFF

assert crc32c(b"123456789") == 0xE3069283  # the standard check value

RAW, DERIVED = 1, 2  # LogKind codes
GOOD, UNCERTAIN, BAD = 1, 2, 3  # QualityClass codes
DISCONNECTED, SILENCE, OVERFLOW, DOWNTIME, ENCODE_FAILURE = 1, 2, 3, 4, 5  # GapCause codes (amendments 3, 5)

def opt(value_bytes):
    """Option: 0x00 for none; 0x01 then the value for some."""
    return u8(0) if value_bytes is None else u8(1) + value_bytes

def quality(cls, native):
    """SourceQuality: class (u8), then Option<u32> native code."""
    return u8(cls) + opt(None if native is None else u32(native))

def late(operator, reason):
    """LateDelivery (amendment 3): operator (text), then reason (text)."""
    return tx(operator) + tx(reason)

def late_backfill(edge, gap_seq):
    """LateDelivery::Backfill (amendment 6): option tag 2, then the gap's RecordRef."""
    return u8(2) + record_ref(edge, RAW, gap_seq)

def log_id(edge, kind):
    return tx(edge) + u8(kind)

def record_ref(edge, kind, seq):
    return log_id(edge, kind) + u64(seq)

def genesis(edge, kind):
    return sha(bs(b"\x73elvedge.genesis.v1") + log_id(edge, kind))

def channel_id(device, proto, address):
    return sha(bs(b"\x73elvedge.channel.v1") + tx(device) + tx(proto) + tx(address))

def envelope_hash(id_, prev, body):
    return sha(bs(b"\x73elvedge.envelope.v1") + u64(id_) + prev + body)

def stored(id_, prev, body, digest):
    """Storage form (ADR 0003): untagged canonical body followed by the hash."""
    return u64(id_) + prev + body + digest

EDGE = "pbg-salts-edge01"
DEV, ADDR = "plc-salts-01", "ns=2;s=Tank1.Level"
ADAPTER, F32BE, F64BE = "fixture-a", 1, 6

g_raw = genesis(EDGE, RAW)
print("genesis_raw", g_raw.hex())
print("genesis_derived", genesis(EDGE, DERIVED).hex())
cid = channel_id(DEV, ADAPTER, ADDR)
print("channel_id", cid.hex())

# One envelope of each record kind, chained in log pbg-salts-edge01/raw,
# then a raw payload with every optional field absent, then a late raw payload
# in F64Be (amendment 3).
MSG = "018f6b2e-7c4a-7d1e-9a3b-5f2c1e0d4b6a"
raw = (u8(1) + tx(DEV) + tx(ADAPTER) + tx(ADDR) + u8(F32BE)
       + bs(bytes([0x41, 0x20, 0, 0])) + u64(3) + i64(1_761_739_200_000)
       + u64(5_000_000) + opt(i64(1_761_739_199_990))
       + opt(tx(MSG)) + opt(quality(UNCERTAIN, 0x40890000))
       + opt(None))
raw_absent = (u8(1) + tx(DEV) + tx(ADAPTER) + tx(ADDR) + u8(F32BE)
              + bs(bytes([0x41, 0x24, 0, 0])) + u64(3) + i64(1_761_739_201_000)
              + u64(6_000_000) + opt(None)
              + opt(None) + opt(None) + opt(None))
MSG_LATE = "018f6b2e-7c4a-7d1e-9a3b-5f2c1e0d4b6b"
raw_late = (u8(1) + tx(DEV) + tx(ADAPTER) + tx(ADDR) + u8(F64BE)
            + bs(struct.pack(">d", 12.5)) + u64(3) + i64(1_761_739_202_000)
            + u64(7_000_000) + opt(None)
            + opt(tx(MSG_LATE)) + opt(None)
            + opt(late("op-1", "pushed from dead letters after outage")))
gap = (u8(2) + cid + u8(DISCONNECTED)
       + i64(1_761_739_200_000) + i64(1_761_739_260_000))
# CheckResult: subject pbg-salts-edge01/raw#1, check "range", outcome Flagged (2).
check = u8(3) + record_ref(EDGE, RAW, 1) + tx("range") + u8(2)
# Tombstone: subject pbg-salts-edge01/derived#3, reason ConfigError (2).
tomb = u8(4) + record_ref(EDGE, DERIVED, 3) + u8(2) + tx("op-1") + tx("wrong scaling")

# Amendment 6: a backfilled raw payload (late tag 2, gap = envelope 2), then two
# GapRecovery records (RecordType 6) closing that gap: Partial/CutShort with
# values, and NotRecoverable/NoHistory with none.
raw_backfill = (u8(1) + tx(DEV) + tx(ADAPTER) + tx(ADDR) + u8(F32BE)
                + bs(bytes([0x41, 0x28, 0, 0])) + u64(4) + i64(1_761_739_300_000)
                + u64(8_000_000) + opt(i64(1_761_739_230_000))
                + opt(None) + opt(quality(GOOD, 0))
                + late_backfill(EDGE, 2))
recovery_partial = (u8(6) + record_ref(EDGE, RAW, 2)
                    + opt(u64(1) + i64(1_761_739_230_000) + i64(1_761_739_230_000))
                    + u8(2) + u8(1))
recovery_none = (u8(6) + record_ref(EDGE, RAW, 2) + opt(None) + u8(3) + u8(1))

# Amendment 8: a GapRecovery with its dedupe summary (RecordType 8): Full, two
# values, one skew duplicate, two conflicts, the first one in full (channel,
# recovered value's encoding, stored source time and payload, recovered
# source time and payload).
recovery_dedupe = (u8(8) + record_ref(EDGE, RAW, 2)
                   + opt(u64(2) + i64(1_761_739_230_000) + i64(1_761_739_240_000))
                   + u8(1)
                   + u64(1)
                   + opt(u64(2) + cid + u8(F32BE)
                         + i64(1_761_739_240_000) + bs(bytes([0x41, 0x30, 0, 0]))
                         + i64(1_761_739_240_000) + bs(bytes([0x41, 0x34, 0, 0]))))

bodies = [raw, gap, check, tomb, raw_absent, raw_late,
          raw_backfill, recovery_partial, recovery_none, recovery_dedupe]
stored_forms = []
prev = g_raw
for n, body in enumerate(bodies, 1):
    h = envelope_hash(n, prev, body)
    stored_forms.append(stored(n, prev, body, h))
    print(f"env{n}", h.hex())
    print(f"stored{n}", stored_forms[-1].hex())
    prev = h

# WAL formats (ADR 0003). Frame of envelope 3; header of the first segment of
# pbg-salts-edge01/raw; manifest of that log in sealing mode (1).
def frame(payload, version=1):
    covered = u8(version) + u32(len(payload)) + payload
    return b"SWLF" + u8(version) + u32(len(payload)) + u32(crc32c(covered)) + payload

def segment_header(fingerprint, first_id, prev):
    covered = u8(1) + fingerprint + u64(first_id) + prev
    return b"SWLS" + covered + u32(crc32c(covered))

def manifest(mode, log_text):
    covered = u8(1) + u8(mode) + u16(len(log_text)) + log_text.encode()
    return b"SWLM" + covered + u32(crc32c(covered))

print("frame3", frame(stored_forms[2]).hex())
print("segment_header", segment_header(g_raw, 1, g_raw).hex())
print("manifest", manifest(1, EDGE + "/raw").hex())

# Amendment 9: command requests and review outcomes in a separate write log.
# Old fixture bytes/hashes above remain unchanged.
WRITE = 4
command_address = "nsu=http://microsoft.com/Opc/OpcPlc/ReferenceTest;s=Scalar_Static_Int16"
command_policy = bytes([0x11]) * 32
command_time = 1_761_739_200_000
command_target = tx("opc-plc") + tx(ADAPTER) + tx(command_address) + u8(2) # I16Be

def command_request(command_id):
    return (u8(9) + u8(1) + tx(command_id) + command_target + i64(20_847)
            + tx("consumer-a") + i64(command_time) + i64(command_time + 30_000)
            + i64(command_time + 10) + tx("simulator round trip") + command_policy)

command_approved = (u8(9) + u8(2) + tx("demo-0001") + record_ref(EDGE, WRITE, 1)
                    + tx("operator-b") + i64(command_time + 20) + command_policy
                    + record_ref(EDGE, RAW, 12) + channel_id("opc-plc", ADAPTER, command_address) + i64(20_846) + i64(command_time + 10))
command_rejected = (u8(9) + u8(3) + tx("demo-0002") + record_ref(EDGE, WRITE, 3)
                    + tx("gateway") + i64(command_time + 20) + u8(1)) # kill switch
command_prev = genesis(EDGE, WRITE)
print("command_genesis", command_prev.hex())
for n, body in enumerate([command_request("demo-0001"), command_approved,
                          command_request("demo-0002"), command_rejected], 1):
    digest = envelope_hash(n, command_prev, body)
    print(f"command_env{n}", digest.hex())
    print(f"command_stored{n}", stored(n, command_prev, body, digest).hex())
    command_prev = digest

# Amendment 10: execution intent/result/read-back; extends, never rewrites, v1 vectors.
def command_observation(seq, value, at):
    return record_ref(EDGE, RAW, seq) + channel_id("opc-plc", ADAPTER, command_address) + i64(value) + i64(at)
execution_bodies = [
    u8(10) + tx("gateway") + i64(command_time+20) + u8(1) + tx("demo-0001") + record_ref(EDGE,WRITE,2) + command_observation(12,20846,command_time+10),
    u8(10) + tx("gateway") + i64(command_time+30) + u8(2) + tx("demo-0001") + record_ref(EDGE,WRITE,5) + u8(1) + u32(0) + tx("accepted"),
    u8(10) + tx("gateway") + i64(command_time+40) + u8(2) + tx("demo-0001") + record_ref(EDGE,WRITE,6) + u8(4) + tx("timeout"),
    u8(10) + tx("gateway") + i64(command_time+50) + u8(3) + tx("demo-0001") + record_ref(EDGE,WRITE,7) + command_observation(13,20847,command_time+45),
    u8(10) + tx("gateway") + i64(command_time+60) + u8(4) + opt(tx("bad-input")) + bytes([0x22])*32 + tx("invalid input"),
]
for n, body in enumerate(execution_bodies,5):
    digest=envelope_hash(n,command_prev,body)
    print(f"execution_env{n}",digest.hex())
    print(f"execution_stored{n}",stored(n,command_prev,body,digest).hex())
    command_prev=digest

# Amendment 11: runtime selection/rejection audit in the raw chain.
runtime_previous=genesis(EDGE, RAW)
for number,outcome in enumerate([1,2,3,4,5,6],1):
    body=(u8(11)+tx("run")+i64(command_time+number)+opt(None if number==1 else bytes([0x33])*32)
          +bytes([0x44])*32+opt(tx("0002"))+opt(record_ref(EDGE,3,7))+u8(outcome)+tx("runtime fixture"))
    digest=envelope_hash(number,runtime_previous,body)
    print(f"runtime_env{number}",digest.hex())
    print(f"runtime_stored{number}",stored(number,runtime_previous,body,digest).hex())
    runtime_previous=digest

# Amendment 12: origin-bound source epochs and reconfiguration gaps.
def source_origin(protocol,endpoint):
    return hashlib.sha256(b"\x73elvedge-source-origin-v1\0"+tx(protocol)+u64(len(endpoint.encode()))+endpoint.encode()).digest()
source_a=source_origin(ADAPTER,"opc.tcp://127.0.0.1:50000")
source_b=source_origin(ADAPTER,"opc.tcp://127.0.0.1:50001")
print("source_origin_a",source_a.hex())
def source_body(origin,selected,history,at,transition):
    return u8(12)+tx("run")+tx("opc-plc")+origin+bytes([selected])*32+history+i64(command_time+at)+transition
source_bodies=[source_body(source_a,0x55,u8(0),1,u8(1)),
    source_body(source_a,0x55,u8(0),2,u8(2)+record_ref(EDGE,RAW,1)),
    source_body(source_b,0x66,u8(1),3,u8(1)),
    source_body(source_b,0x66,u8(1),4,u8(3)+record_ref(EDGE,RAW,3)),
    source_body(source_b,0x77,u8(2)+record_ref(EDGE,RAW,3),5,u8(1)),
    u8(2)+channel_id("opc-plc",ADAPTER,command_address)+u8(6)+i64(command_time+5)+i64(command_time+6)]
source_previous=genesis(EDGE,RAW)
for number,body in enumerate(source_bodies,1):
    digest=envelope_hash(number,source_previous,body)
    print(f"source_env{number}",digest.hex())
    print(f"source_stored{number}",stored(number,source_previous,body,digest).hex())
    source_previous=digest

# Frame version 2 (open records): same envelope bytes; only version 1 frames may hold a site
# after the body.
print("frame3_v2", frame(stored_forms[2], 2).hex())

# Amendment 16: counted gaps. A DiskLow gap (cause 7) in record type 2 carries its count after
# the body: values, first and last receive time. An Overflow gap that counted what it dropped is
# record type 66: the same body and count. Type 2 gaps of other causes stay as they are.
DISK_LOW = 7
counted_channel = channel_id("opc-plc", ADAPTER, command_address)
def counted_gap(kind, cause, values, first, last):
    return (u8(kind) + counted_channel + u8(cause) + i64(command_time + 10) + i64(command_time + 20)
            + u64(values) + i64(command_time + first) + i64(command_time + last))
counted_bodies = [counted_gap(2, DISK_LOW, 3, 11, 19), counted_gap(66, OVERFLOW, 5, 12, 18)]
counted_previous = genesis(EDGE, RAW)
for number, body in enumerate(counted_bodies, 1):
    digest = envelope_hash(number, counted_previous, body)
    print(f"counted_env{number}", digest.hex())
    print(f"counted_stored{number}", stored(number, counted_previous, body, digest).hex())
    counted_previous = digest

# Amendment 17: a sealed write profile (record type 42, FormatProfile) in the definitions log
# (LogKind 6): the cite (text), the digest (the SHA-256 of the canonical form, 32 bytes) and the
# canonical form (length-prefixed bytes), on its own chain.
DEFINITIONS, FORMAT_PROFILE = 6, 42
format_canonical = b'{"id":"kat-json","version":1}'
format_body = u8(FORMAT_PROFILE) + tx("kat-json@1") + sha(format_canonical) + bs(format_canonical)
format_previous = genesis(EDGE, DEFINITIONS)
format_digest = envelope_hash(1, format_previous, format_body)
print("format_env1", format_digest.hex())
print("format_stored1", stored(1, format_previous, format_body, format_digest).hex())
