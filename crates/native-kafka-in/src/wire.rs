//! The Kafka wire subset shared by the client and the loopback simulator:
//! request/response headers, Metadata v4, ListOffsets v1, Fetch v4 and record batch v2.
//! Every decoder is bounded by the frame it reads; nothing allocates from a claimed count.

/// Metadata API key.
pub const METADATA: i16 = 3;
/// Metadata request version used: nullable topic list plus "never create topics".
pub const METADATA_VERSION: i16 = 4;
/// ListOffsets API key.
pub const LIST_OFFSETS: i16 = 2;
/// ListOffsets request version used.
pub const LIST_OFFSETS_VERSION: i16 = 1;
/// Fetch API key.
pub const FETCH: i16 = 1;
/// Fetch request version used (record batch v2, isolation level).
pub const FETCH_VERSION: i16 = 4;
/// ListOffsets timestamp selecting the next offset to be written.
pub const LATEST: i64 = -1;
/// ListOffsets timestamp selecting the oldest retained offset.
pub const EARLIEST: i64 = -2;
/// No error.
pub const NONE: i16 = 0;
/// The requested offset is outside the retained log.
pub const OFFSET_OUT_OF_RANGE: i16 = 1;
/// The topic or partition does not exist on this broker.
pub const UNKNOWN_TOPIC_OR_PARTITION: i16 = 3;
/// The request needs an API or version this broker does not serve.
pub const UNSUPPORTED_VERSION: i16 = 35;
/// Record batch attribute bits for the compression codec.
pub const COMPRESSION_MASK: i16 = 0x07;
/// Record batch attribute bit: timestamps are broker append time.
pub const LOG_APPEND_TIME: i16 = 0x08;
/// Record batch attribute bit: transaction control batch, not data.
pub const CONTROL: i16 = 0x20;
/// Fixed record batch v2 header length from base offset to record count, inclusive.
pub const BATCH_HEADER: usize = 61;

/// A malformed or out-of-budget frame. The text never contains payload bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Malformed(pub &'static str);
type Decoded<T> = Result<T, Malformed>;

/// Big-endian Kafka primitive writer.
#[derive(Default)]
pub struct Writer(pub Vec<u8>);
impl Writer {
    /// int8.
    pub fn i8(&mut self, v: i8) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    /// int16.
    pub fn i16(&mut self, v: i16) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    /// int32.
    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    /// int64.
    pub fn i64(&mut self, v: i64) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    /// Array or string length; lengths here are bounded by Kafka's own int32/int16 fields.
    pub fn len32(&mut self, n: usize) -> &mut Self {
        self.i32(i32::try_from(n).unwrap_or(i32::MAX))
    }
    /// Non-null string.
    pub fn string(&mut self, s: &str) -> &mut Self {
        self.i16(i16::try_from(s.len()).unwrap_or(i16::MAX));
        self.0.extend_from_slice(s.as_bytes());
        self
    }
    /// Nullable string.
    pub fn nullable_string(&mut self, s: Option<&str>) -> &mut Self {
        match s {
            Some(s) => self.string(s),
            None => self.i16(-1),
        }
    }
    /// Nullable bytes with an int32 length.
    pub fn nullable_bytes(&mut self, b: Option<&[u8]>) -> &mut Self {
        match b {
            Some(b) => {
                self.len32(b.len());
                self.0.extend_from_slice(b);
                self
            }
            None => self.i32(-1),
        }
    }
    /// Zigzag varint (int32 range).
    pub fn varint(&mut self, v: i32) -> &mut Self {
        self.varlong(i64::from(v))
    }
    /// Zigzag varlong.
    pub fn varlong(&mut self, v: i64) -> &mut Self {
        let mut z = ((v << 1) ^ (v >> 63)) as u64;
        loop {
            let byte = (z & 0x7f) as u8;
            z >>= 7;
            if z == 0 {
                self.0.push(byte);
                return self;
            }
            self.0.push(byte | 0x80);
        }
    }
    /// Varint-length bytes; -1 for null.
    pub fn varbytes(&mut self, b: Option<&[u8]>) -> &mut Self {
        match b {
            Some(b) => {
                self.varint(i32::try_from(b.len()).unwrap_or(i32::MAX));
                self.0.extend_from_slice(b);
                self
            }
            None => self.varint(-1),
        }
    }
}

/// Bounded big-endian reader over one received frame.
pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}
impl<'a> Reader<'a> {
    /// Read from this frame only.
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }
    /// Unread bytes.
    pub fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }
    /// Take exactly `n` bytes.
    pub fn take(&mut self, n: usize) -> Decoded<&'a [u8]> {
        if n > self.remaining() {
            return Err(Malformed("truncated frame"));
        }
        let out = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }
    fn array<const N: usize>(&mut self) -> Decoded<[u8; N]> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }
    /// int8.
    pub fn i8(&mut self) -> Decoded<i8> {
        Ok(i8::from_be_bytes(self.array()?))
    }
    /// int16.
    pub fn i16(&mut self) -> Decoded<i16> {
        Ok(i16::from_be_bytes(self.array()?))
    }
    /// int32.
    pub fn i32(&mut self) -> Decoded<i32> {
        Ok(i32::from_be_bytes(self.array()?))
    }
    /// uint32.
    pub fn u32(&mut self) -> Decoded<u32> {
        Ok(u32::from_be_bytes(self.array()?))
    }
    /// int64.
    pub fn i64(&mut self) -> Decoded<i64> {
        Ok(i64::from_be_bytes(self.array()?))
    }
    /// Array count; null arrays decode as None. Each element needs at least `min` bytes,
    /// so a hostile count cannot reserve more than the frame holds.
    pub fn count(&mut self, min: usize) -> Decoded<Option<usize>> {
        let n = self.i32()?;
        if n < 0 {
            return Ok(None);
        }
        let n = usize::try_from(n).map_err(|_| Malformed("array count"))?;
        if n.saturating_mul(min.max(1)) > self.remaining() {
            return Err(Malformed("array count exceeds frame"));
        }
        Ok(Some(n))
    }
    /// Non-null array count.
    pub fn len(&mut self, min: usize) -> Decoded<usize> {
        self.count(min)?.ok_or(Malformed("null array"))
    }
    /// Nullable string.
    pub fn nullable_string(&mut self) -> Decoded<Option<String>> {
        let n = self.i16()?;
        if n < 0 {
            return Ok(None);
        }
        let bytes = self.take(usize::try_from(n).map_err(|_| Malformed("string"))?)?;
        String::from_utf8(bytes.to_vec())
            .map(Some)
            .map_err(|_| Malformed("string is not UTF-8"))
    }
    /// Non-null string.
    pub fn string(&mut self) -> Decoded<String> {
        self.nullable_string()?.ok_or(Malformed("null string"))
    }
    /// Nullable bytes with an int32 length.
    pub fn nullable_bytes(&mut self) -> Decoded<Option<&'a [u8]>> {
        let n = self.i32()?;
        if n < 0 {
            return Ok(None);
        }
        Ok(Some(self.take(
            usize::try_from(n).map_err(|_| Malformed("bytes"))?,
        )?))
    }
    /// Zigzag varlong, at most ten bytes.
    pub fn varlong(&mut self) -> Decoded<i64> {
        let mut z = 0u64;
        for shift in (0..70).step_by(7) {
            let byte = self.i8()? as u8;
            z |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(((z >> 1) as i64) ^ -((z & 1) as i64));
            }
        }
        Err(Malformed("varint too long"))
    }
    /// Zigzag varint in int32 range.
    pub fn varint(&mut self) -> Decoded<i32> {
        i32::try_from(self.varlong()?).map_err(|_| Malformed("varint range"))
    }
    /// Varint-length bytes; None for null.
    pub fn varbytes(&mut self) -> Decoded<Option<&'a [u8]>> {
        let n = self.varint()?;
        if n < 0 {
            return Ok(None);
        }
        Ok(Some(self.take(
            usize::try_from(n).map_err(|_| Malformed("bytes"))?,
        )?))
    }
}

/// Request header v1 followed by the body, without the size prefix.
pub fn request(api: i16, version: i16, correlation: i32, client: &str, body: &[u8]) -> Vec<u8> {
    let mut w = Writer::default();
    w.i16(api)
        .i16(version)
        .i32(correlation)
        .nullable_string(Some(client));
    w.0.extend_from_slice(body);
    w.0
}
/// Parsed request header v1 (simulator side).
pub struct RequestHeader {
    /// API key.
    pub api: i16,
    /// API version.
    pub version: i16,
    /// Correlation id echoed in the response.
    pub correlation: i32,
}
/// Split a request frame into header and body reader.
pub fn request_header(frame: &[u8]) -> Decoded<(RequestHeader, Reader<'_>)> {
    let mut r = Reader::new(frame);
    let header = RequestHeader {
        api: r.i16()?,
        version: r.i16()?,
        correlation: r.i32()?,
    };
    r.nullable_string()?;
    Ok((header, r))
}

/// One broker from Metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broker {
    /// Node id used for partition leaders.
    pub node: i32,
    /// Advertised host.
    pub host: String,
    /// Advertised port.
    pub port: i32,
}
/// One partition from Metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartitionMeta {
    /// Partition error code.
    pub error: i16,
    /// Partition index.
    pub partition: i32,
    /// Leader node id, -1 when none.
    pub leader: i32,
}
/// One topic from Metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicMeta {
    /// Topic error code.
    pub error: i16,
    /// Topic name.
    pub name: String,
    /// Broker-internal topic.
    pub internal: bool,
    /// Partitions.
    pub partitions: Vec<PartitionMeta>,
}
/// Metadata v4 response.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    /// Brokers.
    pub brokers: Vec<Broker>,
    /// Topics.
    pub topics: Vec<TopicMeta>,
}
/// Metadata v4 request body: None lists all topics; never creates a topic.
pub fn metadata_request(topics: Option<&[String]>) -> Vec<u8> {
    let mut w = Writer::default();
    match topics {
        Some(topics) => {
            w.len32(topics.len());
            for t in topics {
                w.string(t);
            }
        }
        None => {
            w.i32(-1);
        }
    }
    w.i8(0);
    w.0
}
/// Simulator side: requested topics (None = all).
pub fn decode_metadata_request(r: &mut Reader<'_>) -> Decoded<Option<Vec<String>>> {
    let Some(n) = r.count(2)? else {
        return Ok(None);
    };
    (0..n).map(|_| r.string()).collect::<Decoded<_>>().map(Some)
}
/// Encode a Metadata v4 response body.
pub fn encode_metadata(m: &Metadata) -> Vec<u8> {
    let mut w = Writer::default();
    w.i32(0).len32(m.brokers.len());
    for b in &m.brokers {
        w.i32(b.node)
            .string(&b.host)
            .i32(b.port)
            .nullable_string(None);
    }
    w.nullable_string(None)
        .i32(m.brokers.first().map_or(-1, |b| b.node));
    w.len32(m.topics.len());
    for t in &m.topics {
        w.i16(t.error)
            .string(&t.name)
            .i8(i8::from(t.internal))
            .len32(t.partitions.len());
        for p in &t.partitions {
            w.i16(p.error).i32(p.partition).i32(p.leader);
            w.len32(1).i32(p.leader).len32(1).i32(p.leader);
        }
    }
    w.0
}
/// Decode a Metadata v4 response body.
pub fn decode_metadata(body: &[u8]) -> Decoded<Metadata> {
    let mut r = Reader::new(body);
    r.i32()?; // throttle
    let mut m = Metadata::default();
    for _ in 0..r.len(10)? {
        let node = r.i32()?;
        let host = r.string()?;
        let port = r.i32()?;
        r.nullable_string()?;
        m.brokers.push(Broker { node, host, port });
    }
    r.nullable_string()?; // cluster id
    r.i32()?; // controller
    for _ in 0..r.len(9)? {
        let error = r.i16()?;
        let name = r.string()?;
        let internal = r.i8()? != 0;
        let mut partitions = Vec::new();
        for _ in 0..r.len(18)? {
            let error = r.i16()?;
            let partition = r.i32()?;
            let leader = r.i32()?;
            for _ in 0..r.len(4)? {
                r.i32()?;
            }
            for _ in 0..r.len(4)? {
                r.i32()?;
            }
            partitions.push(PartitionMeta {
                error,
                partition,
                leader,
            });
        }
        m.topics.push(TopicMeta {
            error,
            name,
            internal,
            partitions,
        });
    }
    Ok(m)
}

/// Topic-grouped partition entries, as every request/response here carries them.
pub type ByTopic<T> = Vec<(String, Vec<T>)>;
/// ListOffsets v1 answer for one partition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartitionOffset {
    /// Partition index.
    pub partition: i32,
    /// Error code.
    pub error: i16,
    /// Offset found.
    pub offset: i64,
}
/// ListOffsets v1 request body for (partition, timestamp) entries.
pub fn list_offsets_request(topics: &ByTopic<(i32, i64)>) -> Vec<u8> {
    let mut w = Writer::default();
    w.i32(-1).len32(topics.len());
    for (topic, parts) in topics {
        w.string(topic).len32(parts.len());
        for (p, ts) in parts {
            w.i32(*p).i64(*ts);
        }
    }
    w.0
}
/// Simulator side.
pub fn decode_list_offsets_request(r: &mut Reader<'_>) -> Decoded<ByTopic<(i32, i64)>> {
    r.i32()?;
    let mut out = Vec::new();
    for _ in 0..r.len(6)? {
        let topic = r.string()?;
        let mut parts = Vec::new();
        for _ in 0..r.len(12)? {
            parts.push((r.i32()?, r.i64()?));
        }
        out.push((topic, parts));
    }
    Ok(out)
}
/// Encode a ListOffsets v1 response body.
pub fn encode_list_offsets(topics: &ByTopic<PartitionOffset>) -> Vec<u8> {
    let mut w = Writer::default();
    w.len32(topics.len());
    for (topic, parts) in topics {
        w.string(topic).len32(parts.len());
        for p in parts {
            w.i32(p.partition).i16(p.error).i64(-1).i64(p.offset);
        }
    }
    w.0
}
/// Decode a ListOffsets v1 response body.
pub fn decode_list_offsets(body: &[u8]) -> Decoded<ByTopic<PartitionOffset>> {
    let mut r = Reader::new(body);
    let mut out = Vec::new();
    for _ in 0..r.len(6)? {
        let topic = r.string()?;
        let mut parts = Vec::new();
        for _ in 0..r.len(22)? {
            let partition = r.i32()?;
            let error = r.i16()?;
            r.i64()?;
            let offset = r.i64()?;
            parts.push(PartitionOffset {
                partition,
                error,
                offset,
            });
        }
        out.push((topic, parts));
    }
    Ok(out)
}

/// Fetch v4 request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchRequest {
    /// Long-poll wait.
    pub max_wait_ms: i32,
    /// Whole-response byte budget.
    pub max_bytes: i32,
    /// (partition, fetch offset, partition byte budget) per topic.
    pub topics: ByTopic<(i32, i64, i32)>,
}
/// Fetch v4 request body; read_uncommitted, min_bytes 1.
pub fn fetch_request(f: &FetchRequest) -> Vec<u8> {
    let mut w = Writer::default();
    w.i32(-1).i32(f.max_wait_ms).i32(1).i32(f.max_bytes).i8(0);
    w.len32(f.topics.len());
    for (topic, parts) in &f.topics {
        w.string(topic).len32(parts.len());
        for (p, offset, max) in parts {
            w.i32(*p).i64(*offset).i32(*max);
        }
    }
    w.0
}
/// Simulator side.
pub fn decode_fetch_request(r: &mut Reader<'_>) -> Decoded<FetchRequest> {
    r.i32()?;
    let max_wait_ms = r.i32()?;
    r.i32()?;
    let max_bytes = r.i32()?;
    r.i8()?;
    let mut topics = Vec::new();
    for _ in 0..r.len(6)? {
        let topic = r.string()?;
        let mut parts = Vec::new();
        for _ in 0..r.len(16)? {
            parts.push((r.i32()?, r.i64()?, r.i32()?));
        }
        topics.push((topic, parts));
    }
    Ok(FetchRequest {
        max_wait_ms,
        max_bytes,
        topics,
    })
}
/// One partition of a Fetch v4 response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchPartition {
    /// Partition index.
    pub partition: i32,
    /// Error code.
    pub error: i16,
    /// Next offset to be written.
    pub high_watermark: i64,
    /// Concatenated record batches, possibly ending with a truncated batch.
    pub records: Vec<u8>,
}
/// Encode a Fetch v4 response body.
pub fn encode_fetch(topics: &ByTopic<FetchPartition>) -> Vec<u8> {
    let mut w = Writer::default();
    w.i32(0).len32(topics.len());
    for (topic, parts) in topics {
        w.string(topic).len32(parts.len());
        for p in parts {
            w.i32(p.partition)
                .i16(p.error)
                .i64(p.high_watermark)
                .i64(p.high_watermark)
                .i32(-1)
                .nullable_bytes(Some(&p.records));
        }
    }
    w.0
}
/// Decode a Fetch v4 response body.
pub fn decode_fetch(body: &[u8]) -> Decoded<ByTopic<FetchPartition>> {
    let mut r = Reader::new(body);
    r.i32()?;
    let mut out = Vec::new();
    for _ in 0..r.len(6)? {
        let topic = r.string()?;
        let mut parts = Vec::new();
        for _ in 0..r.len(30)? {
            let partition = r.i32()?;
            let error = r.i16()?;
            let high_watermark = r.i64()?;
            r.i64()?; // last stable offset
            if let Some(n) = r.count(16)? {
                for _ in 0..n {
                    r.i64()?;
                    r.i64()?;
                }
            }
            let records = r.nullable_bytes()?.unwrap_or_default().to_vec();
            parts.push(FetchPartition {
                partition,
                error,
                high_watermark,
                records,
            });
        }
        out.push((topic, parts));
    }
    Ok(out)
}

/// One data record with its absolute offset and its own timestamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// Absolute offset.
    pub offset: i64,
    /// Record timestamp in Unix milliseconds; None when the producer set none (-1).
    pub timestamp: Option<i64>,
    /// Key bytes; None when the producer set no key.
    pub key: Option<Vec<u8>>,
    /// Value bytes; None is a tombstone.
    pub value: Option<Vec<u8>>,
    /// Headers in record order: name bytes and value (None is a null header value).
    pub headers: Vec<Header>,
}
/// One record header: name bytes and optional value bytes.
pub type Header = (Vec<u8>, Option<Vec<u8>>);
/// One record to encode (simulator and tests).
#[derive(Debug, Clone, Copy, Default)]
pub struct Produced<'a> {
    /// Offset delta from the batch base offset.
    pub offset_delta: i32,
    /// Timestamp delta from the batch first timestamp.
    pub timestamp_delta: i64,
    /// Key; None for no key.
    pub key: Option<&'a [u8]>,
    /// Value; None for a tombstone.
    pub value: Option<&'a [u8]>,
    /// Headers: name and optional value.
    pub headers: &'a [(&'a [u8], Option<&'a [u8]>)],
}
/// One decoded batch from a fetch response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Batch {
    /// Uncompressed data records.
    Data {
        /// Offset after the last offset this batch covers.
        next: i64,
        /// Data records.
        records: Vec<Record>,
    },
    /// Transaction marker; covers offsets but carries no data.
    Control {
        /// First offset covered.
        first: i64,
        /// Offset after the batch.
        next: i64,
    },
    /// A batch whose records this package cannot decode (compression or old format).
    Unreadable {
        /// First offset covered.
        first: i64,
        /// Offset after the batch.
        next: i64,
        /// Why it cannot be read.
        reason: &'static str,
    },
}
/// Encode one uncompressed record batch v2 (simulator and tests).
/// `records` are (offset delta, timestamp delta, value).
pub fn encode_batch(
    base_offset: i64,
    attributes: i16,
    first_timestamp: i64,
    records: &[(i32, i64, Option<&[u8]>)],
) -> Vec<u8> {
    let records: Vec<Produced<'_>> = records
        .iter()
        .map(|(offset_delta, timestamp_delta, value)| Produced {
            offset_delta: *offset_delta,
            timestamp_delta: *timestamp_delta,
            value: *value,
            ..Produced::default()
        })
        .collect();
    encode_records(base_offset, attributes, first_timestamp, &records)
}
/// Encode one uncompressed record batch v2 with keys and headers (simulator and tests).
pub fn encode_records(
    base_offset: i64,
    attributes: i16,
    first_timestamp: i64,
    records: &[Produced<'_>],
) -> Vec<u8> {
    let mut body = Writer::default();
    for record in records {
        let mut rec = Writer::default();
        rec.i8(0)
            .varlong(record.timestamp_delta)
            .varint(record.offset_delta)
            .varbytes(record.key)
            .varbytes(record.value)
            .varint(i32::try_from(record.headers.len()).unwrap_or(i32::MAX));
        for (name, value) in record.headers {
            rec.varbytes(Some(name)).varbytes(*value);
        }
        body.varint(i32::try_from(rec.0.len()).unwrap_or(i32::MAX));
        body.0.extend_from_slice(&rec.0);
    }
    let last_delta = records.last().map_or(0, |r| r.offset_delta);
    let max_ts = first_timestamp + records.iter().map(|r| r.timestamp_delta).max().unwrap_or(0);
    let mut tail = Writer::default();
    tail.i16(attributes)
        .i32(last_delta)
        .i64(first_timestamp)
        .i64(max_ts)
        .i64(-1)
        .i16(-1)
        .i32(-1)
        .len32(records.len());
    tail.0.extend_from_slice(&body.0);
    let mut w = Writer::default();
    w.i64(base_offset)
        .len32(tail.0.len() + 9)
        .i32(0)
        .i8(2)
        .i32(crc32c::crc32c(&tail.0) as i32);
    w.0.extend_from_slice(&tail.0);
    w.0
}
/// Decode the concatenated batches of one partition. A truncated final batch (the
/// broker cut the response at its byte budget) ends decoding without error.
pub fn decode_batches(mut bytes: &[u8]) -> Decoded<Vec<Batch>> {
    let mut out = Vec::new();
    while bytes.len() >= 12 {
        let mut head = Reader::new(bytes);
        let base = head.i64()?;
        let length = usize::try_from(head.i32()?).map_err(|_| Malformed("batch length"))?;
        if bytes.len() < 12 + length {
            break;
        }
        let (batch, rest) = bytes.split_at(12 + length);
        bytes = rest;
        out.push(decode_batch(base, batch)?);
    }
    Ok(out)
}
fn decode_batch(base: i64, batch: &[u8]) -> Decoded<Batch> {
    let mut r = Reader::new(batch);
    r.take(12)?;
    r.i32()?; // partition leader epoch
    let magic = r.i8()?;
    if magic != 2 {
        // Message set v0/v1: one wrapper covers through its own offset.
        return Ok(Batch::Unreadable {
            first: base,
            next: base + 1,
            reason: "message format before record batch v2",
        });
    }
    let crc = r.u32()?;
    let checked = &batch[r.pos..];
    if crc32c::crc32c(checked) != crc {
        return Err(Malformed("record batch CRC mismatch"));
    }
    let attributes = r.i16()?;
    let last_delta = r.i32()?;
    let first_ts = r.i64()?;
    let max_ts = r.i64()?;
    r.take(14)?; // producer id, epoch, base sequence
    let count = r.i32()?;
    let next = base
        .checked_add(i64::from(last_delta))
        .and_then(|v| v.checked_add(1))
        .ok_or(Malformed("offset range"))?;
    if attributes & CONTROL != 0 {
        return Ok(Batch::Control { first: base, next });
    }
    if attributes & COMPRESSION_MASK != 0 {
        return Ok(Batch::Unreadable {
            first: base,
            next,
            reason: "compressed record batch",
        });
    }
    let count = usize::try_from(count).map_err(|_| Malformed("record count"))?;
    if count.saturating_mul(7) > r.remaining() {
        return Err(Malformed("record count exceeds batch"));
    }
    let mut records = Vec::with_capacity(count);
    for _ in 0..count {
        let length = usize::try_from(r.varint()?).map_err(|_| Malformed("record length"))?;
        let mut rec = Reader::new(r.take(length)?);
        rec.i8()?;
        let ts_delta = rec.varlong()?;
        let offset_delta = rec.varint()?;
        let key = rec.varbytes()?.map(<[u8]>::to_vec);
        let value = rec.varbytes()?.map(<[u8]>::to_vec);
        let count = usize::try_from(rec.varint()?).map_err(|_| Malformed("header count"))?;
        if count.saturating_mul(2) > rec.remaining() {
            return Err(Malformed("header count exceeds record"));
        }
        let mut headers = Vec::with_capacity(count);
        for _ in 0..count {
            let name = rec.varbytes()?.ok_or(Malformed("null header name"))?;
            headers.push((name.to_vec(), rec.varbytes()?.map(<[u8]>::to_vec)));
        }
        let timestamp = if attributes & LOG_APPEND_TIME != 0 {
            max_ts
        } else {
            first_ts.saturating_add(ts_delta)
        };
        records.push(Record {
            offset: base + i64::from(offset_delta),
            timestamp: (timestamp >= 0).then_some(timestamp),
            key,
            value,
            headers,
        });
    }
    Ok(Batch::Data { next, records })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn varints_round_trip() {
        for v in [0i64, 1, -1, 63, -64, 64, 300, i64::from(i32::MAX), i64::MIN] {
            let mut w = Writer::default();
            w.varlong(v);
            assert_eq!(Reader::new(&w.0).varlong().unwrap(), v);
        }
    }

    #[test]
    fn batch_round_trips_and_truncated_tail_is_ignored() {
        let mut bytes = encode_batch(10, 0, 1_000, &[(0, 0, Some(b"a")), (2, 5, None)]);
        let second = encode_batch(13, 0, 2_000, &[(0, 0, Some(b"b"))]);
        bytes.extend_from_slice(&second[..second.len() - 3]);
        let batches = decode_batches(&bytes).unwrap();
        assert_eq!(
            batches,
            vec![Batch::Data {
                next: 13,
                records: vec![
                    Record {
                        offset: 10,
                        timestamp: Some(1_000),
                        key: None,
                        value: Some(b"a".to_vec()),
                        headers: vec![],
                    },
                    Record {
                        offset: 12,
                        timestamp: Some(1_005),
                        key: None,
                        value: None,
                        headers: vec![],
                    },
                ]
            }]
        );
    }

    #[test]
    fn keys_and_headers_are_kept() {
        let headers: [(&[u8], Option<&[u8]>); 2] = [(b"h1", Some(b"v")), (b"h2", None)];
        let bytes = encode_records(
            3,
            0,
            7,
            &[Produced {
                key: Some(b"k"),
                value: Some(b"x"),
                headers: &headers,
                ..Produced::default()
            }],
        );
        let Batch::Data { records, .. } = &decode_batches(&bytes).unwrap()[0] else {
            panic!("data");
        };
        assert_eq!(records[0].key.as_deref(), Some(&b"k"[..]));
        assert_eq!(
            records[0].headers,
            vec![
                (b"h1".to_vec(), Some(b"v".to_vec())),
                (b"h2".to_vec(), None)
            ]
        );
    }

    #[test]
    fn corrupted_batch_is_refused_and_flags_are_classified() {
        let mut bytes = encode_batch(0, 0, 1, &[(0, 0, Some(b"x"))]);
        let end = bytes.len() - 1;
        bytes[end] ^= 1;
        assert!(decode_batches(&bytes).is_err());
        let control = encode_batch(4, CONTROL, 1, &[(0, 0, Some(b"m"))]);
        assert_eq!(
            decode_batches(&control).unwrap(),
            vec![Batch::Control { first: 4, next: 5 }]
        );
        let snappy = encode_batch(4, 2, 1, &[(0, 0, Some(b"m")), (1, 0, Some(b"n"))]);
        assert!(matches!(
            decode_batches(&snappy).unwrap()[..],
            [Batch::Unreadable {
                first: 4,
                next: 6,
                ..
            }]
        ));
        let appended = encode_batch(0, LOG_APPEND_TIME, 5, &[(0, 7, Some(b"x"))]);
        let Batch::Data { records, .. } = &decode_batches(&appended).unwrap()[0] else {
            panic!("data");
        };
        assert_eq!(records[0].timestamp, Some(12));
    }

    #[test]
    fn messages_round_trip() {
        let m = Metadata {
            brokers: vec![Broker {
                node: 0,
                host: "127.0.0.1".into(),
                port: 9092,
            }],
            topics: vec![TopicMeta {
                error: 0,
                name: "t".into(),
                internal: false,
                partitions: vec![PartitionMeta {
                    error: 0,
                    partition: 0,
                    leader: 0,
                }],
            }],
        };
        assert_eq!(decode_metadata(&encode_metadata(&m)).unwrap(), m);
        let req = FetchRequest {
            max_wait_ms: 5,
            max_bytes: 100,
            topics: vec![("t".into(), vec![(0, 3, 50)])],
        };
        assert_eq!(
            decode_fetch_request(&mut Reader::new(&fetch_request(&req))).unwrap(),
            req
        );
        let resp = vec![(
            "t".to_owned(),
            vec![FetchPartition {
                partition: 0,
                error: 0,
                high_watermark: 9,
                records: vec![1, 2],
            }],
        )];
        assert_eq!(decode_fetch(&encode_fetch(&resp)).unwrap(), resp);
        let lo = vec![(
            "t".to_owned(),
            vec![PartitionOffset {
                partition: 0,
                error: 0,
                offset: 7,
            }],
        )];
        assert_eq!(decode_list_offsets(&encode_list_offsets(&lo)).unwrap(), lo);
    }
}
