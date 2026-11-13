//! The AMQP 0-9-1 subset the RabbitMQ packages speak: frames, the methods they
//! send or meet, field tables and the basic content header. Shared by the
//! clients, the loopback simulators and the development-only smoke programs.
use std::time::Instant;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

/// Protocol header a client sends first: "AMQP", 0, 0, 9, 1.
pub const PROTOCOL_HEADER: [u8; 8] = *b"AMQP\x00\x00\x09\x01";
/// Every frame ends with this octet.
pub const FRAME_END: u8 = 0xCE;
/// The smallest frame_max a peer may negotiate.
pub const MIN_FRAME: usize = 4096;
/// Method frame type.
pub const METHOD: u8 = 1;
/// Content header frame type.
pub const HEADER: u8 = 2;
/// Content body frame type.
pub const BODY: u8 = 3;
/// Heartbeat frame type.
pub const HEARTBEAT: u8 = 8;
/// The basic class id carried in content headers.
pub const BASIC_CLASS: u16 = 60;
/// Field tables and arrays nest at most this deep.
const DEPTH: usize = 16;

/// One decoded frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Frame type octet.
    pub kind: u8,
    /// Channel number; 0 is the connection.
    pub channel: u16,
    /// Frame payload without its end octet.
    pub payload: Vec<u8>,
}

/// A field-table value of the kinds RabbitMQ sends.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `t`
    Bool(bool),
    /// `b`
    I8(i8),
    /// `B`
    U8(u8),
    /// `s`
    I16(i16),
    /// `u`
    U16(u16),
    /// `I`
    I32(i32),
    /// `i`
    U32(u32),
    /// `l`
    I64(i64),
    /// `f`
    F32(f32),
    /// `d`
    F64(f64),
    /// `D`: scale and unscaled value.
    Decimal(u8, u32),
    /// `S`
    LongStr(Vec<u8>),
    /// `x`
    Bytes(Vec<u8>),
    /// `A`
    Array(Vec<Value>),
    /// `T`
    Timestamp(u64),
    /// `F`
    Table(Table),
    /// `V`
    Void,
}
/// An ordered field table.
pub type Table = Vec<(String, Value)>;

/// Look up one field of a table.
pub fn field<'a>(table: &'a Table, name: &str) -> Option<&'a Value> {
    table
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}
/// Text of a long-string field, if present.
pub fn text(table: &Table, name: &str) -> Option<String> {
    match field(table, name)? {
        Value::LongStr(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

/// Reply code and text of a Connection.Close or Channel.Close.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Close {
    /// AMQP reply code, e.g. 404.
    pub code: u16,
    /// Server reply text, e.g. "NOT_FOUND - no exchange ...".
    pub text: String,
    /// Class of the failing method, or 0.
    pub class: u16,
    /// Method of the failing method, or 0.
    pub method: u16,
}
impl std::fmt::Display for Close {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.code, self.text)
    }
}

/// The methods this package sends or meets.
#[derive(Debug, Clone, PartialEq)]
pub enum Method {
    /// connection.start
    ConnectionStart {
        /// Major protocol version, 0.
        major: u8,
        /// Minor protocol version, 9.
        minor: u8,
        /// Server properties, including "version".
        properties: Table,
        /// Space-separated SASL mechanisms.
        mechanisms: String,
        /// Space-separated locales.
        locales: String,
    },
    /// connection.start-ok
    ConnectionStartOk {
        /// Client properties.
        properties: Table,
        /// Chosen SASL mechanism.
        mechanism: String,
        /// SASL response; may hold a password, never formatted.
        response: Vec<u8>,
        /// Chosen locale.
        locale: String,
    },
    /// connection.secure (a challenge this package does not answer)
    ConnectionSecure,
    /// connection.tune
    ConnectionTune {
        /// Highest channel number, 0 for no limit.
        channel_max: u16,
        /// Largest frame, 0 for no limit.
        frame_max: u32,
        /// Heartbeat seconds, 0 for none.
        heartbeat: u16,
    },
    /// connection.tune-ok
    ConnectionTuneOk {
        /// Chosen highest channel number.
        channel_max: u16,
        /// Chosen largest frame.
        frame_max: u32,
        /// Chosen heartbeat seconds.
        heartbeat: u16,
    },
    /// connection.open
    ConnectionOpen {
        /// Virtual host.
        vhost: String,
    },
    /// connection.open-ok
    ConnectionOpenOk,
    /// connection.close
    ConnectionClose(Close),
    /// connection.close-ok
    ConnectionCloseOk,
    /// connection.blocked
    ConnectionBlocked(String),
    /// connection.unblocked
    ConnectionUnblocked,
    /// channel.open
    ChannelOpen,
    /// channel.open-ok
    ChannelOpenOk,
    /// channel.close
    ChannelClose(Close),
    /// channel.close-ok
    ChannelCloseOk,
    /// exchange.declare
    ExchangeDeclare {
        /// Exchange name.
        exchange: String,
        /// Exchange type, e.g. "direct".
        kind: String,
        /// Only check that it exists.
        passive: bool,
        /// Survive a broker restart.
        durable: bool,
    },
    /// exchange.declare-ok
    ExchangeDeclareOk,
    /// queue.declare
    QueueDeclare {
        /// Queue name.
        queue: String,
        /// Only check that it exists.
        passive: bool,
        /// Survive a broker restart.
        durable: bool,
    },
    /// queue.declare-ok
    QueueDeclareOk {
        /// Queue name.
        queue: String,
        /// Ready messages.
        messages: u32,
        /// Active consumers.
        consumers: u32,
    },
    /// basic.qos
    BasicQos {
        /// Unacknowledged deliveries allowed.
        prefetch_count: u16,
    },
    /// basic.qos-ok
    BasicQosOk,
    /// basic.consume
    BasicConsume {
        /// Queue to consume.
        queue: String,
        /// Consumer tag.
        tag: String,
    },
    /// basic.consume-ok
    BasicConsumeOk {
        /// Consumer tag.
        tag: String,
    },
    /// basic.cancel; the server sends it when a consumed queue is deleted.
    BasicCancel {
        /// Consumer tag.
        tag: String,
    },
    /// basic.cancel-ok
    BasicCancelOk {
        /// Consumer tag.
        tag: String,
    },
    /// basic.publish
    BasicPublish {
        /// Exchange, "" for the default exchange.
        exchange: String,
        /// Routing key.
        routing_key: String,
        /// Return the message when no queue takes it.
        mandatory: bool,
    },
    /// basic.return
    BasicReturn {
        /// Why the message was returned.
        reply: Close,
        /// Exchange it was published to.
        exchange: String,
        /// Routing key it was published with.
        routing_key: String,
    },
    /// basic.deliver
    BasicDeliver {
        /// Consumer tag.
        tag: String,
        /// Delivery tag to acknowledge.
        delivery_tag: u64,
        /// Delivered before.
        redelivered: bool,
        /// Exchange it was published to.
        exchange: String,
        /// Routing key it was published with.
        routing_key: String,
    },
    /// basic.ack
    BasicAck {
        /// Delivery tag.
        delivery_tag: u64,
        /// Also every lower tag.
        multiple: bool,
    },
    /// basic.nack
    BasicNack {
        /// Delivery tag.
        delivery_tag: u64,
        /// Also every lower tag.
        multiple: bool,
        /// Requeue (consumer side only).
        requeue: bool,
    },
    /// confirm.select
    ConfirmSelect,
    /// confirm.select-ok
    ConfirmSelectOk,
}

/// Bounded cursor over one payload.
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    /// Read from the start of `bytes`.
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }
    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(count)
            .filter(|end| *end <= self.bytes.len())
            .ok_or("truncated AMQP field")?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }
    /// One octet.
    pub fn u8(&mut self) -> Result<u8, String> {
        Ok(self.array::<1>()?[0])
    }
    /// Big-endian u16.
    pub fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_be_bytes(self.array()?))
    }
    /// Big-endian u32.
    pub fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_be_bytes(self.array()?))
    }
    /// Big-endian u64.
    pub fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_be_bytes(self.array()?))
    }
    /// Short string as text.
    pub fn short(&mut self) -> Result<String, String> {
        let len = self.u8()? as usize;
        Ok(String::from_utf8_lossy(self.take(len)?).into_owned())
    }
    /// Long string as bytes.
    pub fn long(&mut self) -> Result<Vec<u8>, String> {
        let len = self.u32()? as usize;
        Ok(self.take(len)?.to_vec())
    }
    /// Field table.
    pub fn table(&mut self) -> Result<Table, String> {
        self.table_at(0)
    }
    fn table_at(&mut self, depth: usize) -> Result<Table, String> {
        if depth > DEPTH {
            return Err("AMQP field table nests too deeply".into());
        }
        let len = self.u32()? as usize;
        Reader::new(self.take(len)?).fields(depth)
    }
    /// Every remaining byte as the fields of one table.
    fn fields(&mut self, depth: usize) -> Result<Table, String> {
        let mut table = Vec::new();
        while self.at < self.bytes.len() {
            let name = self.short()?;
            let value = self.value(depth)?;
            table.push((name, value));
        }
        Ok(table)
    }
    fn value(&mut self, depth: usize) -> Result<Value, String> {
        Ok(match self.u8()? {
            b't' => Value::Bool(self.u8()? != 0),
            b'b' => Value::I8(i8::from_be_bytes(self.array()?)),
            b'B' => Value::U8(self.u8()?),
            b's' => Value::I16(i16::from_be_bytes(self.array()?)),
            b'u' => Value::U16(self.u16()?),
            b'I' => Value::I32(i32::from_be_bytes(self.array()?)),
            b'i' => Value::U32(self.u32()?),
            b'l' => Value::I64(i64::from_be_bytes(self.array()?)),
            b'f' => Value::F32(f32::from_be_bytes(self.array()?)),
            b'd' => Value::F64(f64::from_be_bytes(self.array()?)),
            b'D' => Value::Decimal(self.u8()?, self.u32()?),
            b'S' => Value::LongStr(self.long()?),
            b'x' => Value::Bytes(self.long()?),
            b'T' => Value::Timestamp(self.u64()?),
            b'F' => Value::Table(self.table_at(depth + 1)?),
            b'V' => Value::Void,
            b'A' => {
                if depth >= DEPTH {
                    return Err("AMQP field array nests too deeply".into());
                }
                let len = self.u32()? as usize;
                let mut inner = Reader::new(self.take(len)?);
                let mut items = Vec::new();
                while inner.at < inner.bytes.len() {
                    items.push(inner.value(depth + 1)?);
                }
                Value::Array(items)
            }
            other => return Err(format!("unsupported AMQP field type 0x{other:02x}")),
        })
    }
    /// Fail unless every byte was read.
    pub fn finish(&self) -> Result<(), String> {
        if self.at == self.bytes.len() {
            Ok(())
        } else {
            Err("trailing bytes in AMQP payload".into())
        }
    }
}

/// Growable payload writer.
#[derive(Default)]
pub struct Writer(pub Vec<u8>);
impl Writer {
    /// One octet.
    pub fn u8(&mut self, value: u8) -> &mut Self {
        self.0.push(value);
        self
    }
    /// Big-endian u16.
    pub fn u16(&mut self, value: u16) -> &mut Self {
        self.0.extend_from_slice(&value.to_be_bytes());
        self
    }
    /// Big-endian u32.
    pub fn u32(&mut self, value: u32) -> &mut Self {
        self.0.extend_from_slice(&value.to_be_bytes());
        self
    }
    /// Big-endian u64.
    pub fn u64(&mut self, value: u64) -> &mut Self {
        self.0.extend_from_slice(&value.to_be_bytes());
        self
    }
    /// Short string, at most 255 bytes.
    pub fn short(&mut self, value: &str) -> Result<&mut Self, String> {
        let len = u8::try_from(value.len()).map_err(|_| "AMQP short string exceeds 255 bytes")?;
        self.u8(len).0.extend_from_slice(value.as_bytes());
        Ok(self)
    }
    /// Long string.
    pub fn long(&mut self, value: &[u8]) -> Result<&mut Self, String> {
        let len = u32::try_from(value.len()).map_err(|_| "AMQP long string too large")?;
        self.u32(len).0.extend_from_slice(value);
        Ok(self)
    }
    /// Field table.
    pub fn table(&mut self, table: &Table) -> Result<&mut Self, String> {
        let mut inner = Writer::default();
        for (name, value) in table {
            inner.short(name)?;
            inner.value(value)?;
        }
        self.long(&inner.0)
    }
    fn value(&mut self, value: &Value) -> Result<(), String> {
        match value {
            Value::Bool(v) => {
                self.u8(b't').u8(u8::from(*v));
            }
            Value::I8(v) => {
                self.u8(b'b').0.extend_from_slice(&v.to_be_bytes());
            }
            Value::U8(v) => {
                self.u8(b'B').u8(*v);
            }
            Value::I16(v) => {
                self.u8(b's').0.extend_from_slice(&v.to_be_bytes());
            }
            Value::U16(v) => {
                self.u8(b'u').u16(*v);
            }
            Value::I32(v) => {
                self.u8(b'I').0.extend_from_slice(&v.to_be_bytes());
            }
            Value::U32(v) => {
                self.u8(b'i').u32(*v);
            }
            Value::I64(v) => {
                self.u8(b'l').0.extend_from_slice(&v.to_be_bytes());
            }
            Value::F32(v) => {
                self.u8(b'f').0.extend_from_slice(&v.to_be_bytes());
            }
            Value::F64(v) => {
                self.u8(b'd').0.extend_from_slice(&v.to_be_bytes());
            }
            Value::Decimal(scale, v) => {
                self.u8(b'D').u8(*scale).u32(*v);
            }
            Value::LongStr(v) => {
                self.u8(b'S').long(v)?;
            }
            Value::Bytes(v) => {
                self.u8(b'x').long(v)?;
            }
            Value::Timestamp(v) => {
                self.u8(b'T').u64(*v);
            }
            Value::Table(v) => {
                self.u8(b'F').table(v)?;
            }
            Value::Void => {
                self.u8(b'V');
            }
            Value::Array(items) => {
                let mut inner = Writer::default();
                for item in items {
                    inner.value(item)?;
                }
                self.u8(b'A').long(&inner.0)?;
            }
        }
        Ok(())
    }
}

fn bits(flags: &[bool]) -> u8 {
    flags
        .iter()
        .enumerate()
        .fold(0, |acc, (i, set)| acc | (u8::from(*set) << i))
}

impl Method {
    /// Encode as a method frame payload.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let mut w = Writer::default();
        match self {
            Method::ConnectionStart {
                major,
                minor,
                properties,
                mechanisms,
                locales,
            } => {
                w.u16(10).u16(10).u8(*major).u8(*minor).table(properties)?;
                w.long(mechanisms.as_bytes())?.long(locales.as_bytes())?;
            }
            Method::ConnectionStartOk {
                properties,
                mechanism,
                response,
                locale,
            } => {
                w.u16(10).u16(11).table(properties)?.short(mechanism)?;
                w.long(response)?.short(locale)?;
            }
            Method::ConnectionSecure => {
                w.u16(10).u16(20).long(&[])?;
            }
            Method::ConnectionTune {
                channel_max,
                frame_max,
                heartbeat,
            } => {
                w.u16(10)
                    .u16(30)
                    .u16(*channel_max)
                    .u32(*frame_max)
                    .u16(*heartbeat);
            }
            Method::ConnectionTuneOk {
                channel_max,
                frame_max,
                heartbeat,
            } => {
                w.u16(10)
                    .u16(31)
                    .u16(*channel_max)
                    .u32(*frame_max)
                    .u16(*heartbeat);
            }
            Method::ConnectionOpen { vhost } => {
                w.u16(10).u16(40).short(vhost)?.short("")?.u8(0);
            }
            Method::ConnectionOpenOk => {
                w.u16(10).u16(41).short("")?;
            }
            Method::ConnectionClose(close) => {
                w.u16(10).u16(50).u16(close.code).short(&close.text)?;
                w.u16(close.class).u16(close.method);
            }
            Method::ConnectionCloseOk => {
                w.u16(10).u16(51);
            }
            Method::ConnectionBlocked(reason) => {
                w.u16(10).u16(60).short(reason)?;
            }
            Method::ConnectionUnblocked => {
                w.u16(10).u16(61);
            }
            Method::ChannelOpen => {
                w.u16(20).u16(10).short("")?;
            }
            Method::ChannelOpenOk => {
                w.u16(20).u16(11).long(&[])?;
            }
            Method::ChannelClose(close) => {
                w.u16(20).u16(40).u16(close.code).short(&close.text)?;
                w.u16(close.class).u16(close.method);
            }
            Method::ChannelCloseOk => {
                w.u16(20).u16(41);
            }
            Method::ExchangeDeclare {
                exchange,
                kind,
                passive,
                durable,
            } => {
                w.u16(40).u16(10).u16(0).short(exchange)?.short(kind)?;
                w.u8(bits(&[*passive, *durable, false, false, false]))
                    .table(&Vec::new())?;
            }
            Method::ExchangeDeclareOk => {
                w.u16(40).u16(11);
            }
            Method::QueueDeclare {
                queue,
                passive,
                durable,
            } => {
                w.u16(50).u16(10).u16(0).short(queue)?;
                w.u8(bits(&[*passive, *durable, false, false, false]))
                    .table(&Vec::new())?;
            }
            Method::QueueDeclareOk {
                queue,
                messages,
                consumers,
            } => {
                w.u16(50)
                    .u16(11)
                    .short(queue)?
                    .u32(*messages)
                    .u32(*consumers);
            }
            Method::BasicQos { prefetch_count } => {
                w.u16(60).u16(10).u32(0).u16(*prefetch_count).u8(0);
            }
            Method::BasicQosOk => {
                w.u16(60).u16(11);
            }
            Method::BasicConsume { queue, tag } => {
                w.u16(60).u16(20).u16(0).short(queue)?.short(tag)?;
                w.u8(0).table(&Vec::new())?;
            }
            Method::BasicConsumeOk { tag } => {
                w.u16(60).u16(21).short(tag)?;
            }
            Method::BasicCancel { tag } => {
                w.u16(60).u16(30).short(tag)?.u8(0);
            }
            Method::BasicCancelOk { tag } => {
                w.u16(60).u16(31).short(tag)?;
            }
            Method::BasicPublish {
                exchange,
                routing_key,
                mandatory,
            } => {
                w.u16(60)
                    .u16(40)
                    .u16(0)
                    .short(exchange)?
                    .short(routing_key)?;
                w.u8(bits(&[*mandatory, false]));
            }
            Method::BasicReturn {
                reply,
                exchange,
                routing_key,
            } => {
                w.u16(60).u16(50).u16(reply.code).short(&reply.text)?;
                w.short(exchange)?.short(routing_key)?;
            }
            Method::BasicDeliver {
                tag,
                delivery_tag,
                redelivered,
                exchange,
                routing_key,
            } => {
                w.u16(60).u16(60).short(tag)?.u64(*delivery_tag);
                w.u8(u8::from(*redelivered))
                    .short(exchange)?
                    .short(routing_key)?;
            }
            Method::BasicAck {
                delivery_tag,
                multiple,
            } => {
                w.u16(60).u16(80).u64(*delivery_tag).u8(u8::from(*multiple));
            }
            Method::BasicNack {
                delivery_tag,
                multiple,
                requeue,
            } => {
                w.u16(60)
                    .u16(120)
                    .u64(*delivery_tag)
                    .u8(bits(&[*multiple, *requeue]));
            }
            Method::ConfirmSelect => {
                w.u16(85).u16(10).u8(0);
            }
            Method::ConfirmSelectOk => {
                w.u16(85).u16(11);
            }
        }
        Ok(w.0)
    }

    /// Decode one method frame payload.
    pub fn decode(payload: &[u8]) -> Result<Self, String> {
        let mut r = Reader::new(payload);
        let class = r.u16()?;
        let id = r.u16()?;
        let close = |r: &mut Reader| -> Result<Close, String> {
            Ok(Close {
                code: r.u16()?,
                text: r.short()?,
                class: r.u16()?,
                method: r.u16()?,
            })
        };
        let method = match (class, id) {
            (10, 10) => Method::ConnectionStart {
                major: r.u8()?,
                minor: r.u8()?,
                properties: r.table()?,
                mechanisms: String::from_utf8_lossy(&r.long()?).into_owned(),
                locales: String::from_utf8_lossy(&r.long()?).into_owned(),
            },
            (10, 11) => Method::ConnectionStartOk {
                properties: r.table()?,
                mechanism: r.short()?,
                response: r.long()?,
                locale: r.short()?,
            },
            (10, 20) => {
                r.long()?;
                Method::ConnectionSecure
            }
            (10, 30) => Method::ConnectionTune {
                channel_max: r.u16()?,
                frame_max: r.u32()?,
                heartbeat: r.u16()?,
            },
            (10, 31) => Method::ConnectionTuneOk {
                channel_max: r.u16()?,
                frame_max: r.u32()?,
                heartbeat: r.u16()?,
            },
            (10, 40) => {
                let vhost = r.short()?;
                r.short()?;
                r.u8()?;
                Method::ConnectionOpen { vhost }
            }
            (10, 41) => {
                r.short()?;
                Method::ConnectionOpenOk
            }
            (10, 50) => Method::ConnectionClose(close(&mut r)?),
            (10, 51) => Method::ConnectionCloseOk,
            (10, 60) => Method::ConnectionBlocked(r.short()?),
            (10, 61) => Method::ConnectionUnblocked,
            (20, 10) => {
                r.short()?;
                Method::ChannelOpen
            }
            (20, 11) => {
                r.long()?;
                Method::ChannelOpenOk
            }
            (20, 40) => Method::ChannelClose(close(&mut r)?),
            (20, 41) => Method::ChannelCloseOk,
            (40, 10) => {
                r.u16()?;
                let exchange = r.short()?;
                let kind = r.short()?;
                let flags = r.u8()?;
                r.table()?;
                Method::ExchangeDeclare {
                    exchange,
                    kind,
                    passive: flags & 1 != 0,
                    durable: flags & 2 != 0,
                }
            }
            (40, 11) => Method::ExchangeDeclareOk,
            (50, 10) => {
                r.u16()?;
                let queue = r.short()?;
                let flags = r.u8()?;
                r.table()?;
                Method::QueueDeclare {
                    queue,
                    passive: flags & 1 != 0,
                    durable: flags & 2 != 0,
                }
            }
            (50, 11) => Method::QueueDeclareOk {
                queue: r.short()?,
                messages: r.u32()?,
                consumers: r.u32()?,
            },
            (60, 10) => {
                r.u32()?;
                let prefetch_count = r.u16()?;
                r.u8()?;
                Method::BasicQos { prefetch_count }
            }
            (60, 11) => Method::BasicQosOk,
            (60, 20) => {
                r.u16()?;
                let queue = r.short()?;
                let tag = r.short()?;
                r.u8()?;
                r.table()?;
                Method::BasicConsume { queue, tag }
            }
            (60, 21) => Method::BasicConsumeOk { tag: r.short()? },
            (60, 30) => {
                let tag = r.short()?;
                r.u8()?;
                Method::BasicCancel { tag }
            }
            (60, 31) => Method::BasicCancelOk { tag: r.short()? },
            (60, 40) => {
                r.u16()?;
                let exchange = r.short()?;
                let routing_key = r.short()?;
                let flags = r.u8()?;
                Method::BasicPublish {
                    exchange,
                    routing_key,
                    mandatory: flags & 1 != 0,
                }
            }
            (60, 50) => Method::BasicReturn {
                reply: Close {
                    code: r.u16()?,
                    text: r.short()?,
                    class: 60,
                    method: 40,
                },
                exchange: r.short()?,
                routing_key: r.short()?,
            },
            (60, 60) => Method::BasicDeliver {
                tag: r.short()?,
                delivery_tag: r.u64()?,
                redelivered: r.u8()? & 1 != 0,
                exchange: r.short()?,
                routing_key: r.short()?,
            },
            (60, 80) => Method::BasicAck {
                delivery_tag: r.u64()?,
                multiple: r.u8()? & 1 != 0,
            },
            (60, 120) => {
                let delivery_tag = r.u64()?;
                let flags = r.u8()?;
                Method::BasicNack {
                    delivery_tag,
                    multiple: flags & 1 != 0,
                    requeue: flags & 2 != 0,
                }
            }
            (85, 10) => {
                r.u8()?;
                Method::ConfirmSelect
            }
            (85, 11) => Method::ConfirmSelectOk,
            _ => return Err(format!("unsupported AMQP method {class}.{id}")),
        };
        r.finish()?;
        Ok(method)
    }
    /// Whether a content header and body frames follow this method.
    pub fn has_content(&self) -> bool {
        matches!(
            self,
            Method::BasicPublish { .. } | Method::BasicReturn { .. } | Method::BasicDeliver { .. }
        )
    }
}

/// Decode the content of a field table (the bytes after its length prefix).
pub fn decode_table(content: &[u8]) -> Result<Table, String> {
    Reader::new(content).fields(0)
}
/// Encode a field table without its length prefix, as `raw_headers` holds it.
pub fn encode_table(table: &Table) -> Result<Vec<u8>, String> {
    let mut w = Writer::default();
    w.table(table)?;
    Ok(w.0.split_off(4))
}

/// The basic properties this package writes or reads; others are skipped.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Properties {
    /// MIME content type.
    pub content_type: Option<String>,
    /// Application headers, decoded. On a received message this is None when the
    /// header table holds a field type this codec does not know (`raw_headers`
    /// still carries it): an unknown header never breaks a delivery.
    pub headers: Option<Table>,
    /// The exact header field table as received (without its length prefix).
    /// When set for sending it is written as is, in place of `headers`.
    pub raw_headers: Option<Vec<u8>>,
    /// 1 transient, 2 persistent.
    pub delivery_mode: Option<u8>,
    /// Application message id.
    pub message_id: Option<String>,
    /// Message time in seconds since the Unix epoch.
    pub timestamp: Option<u64>,
}

/// Encode a basic content header payload.
pub fn encode_header(body_size: u64, properties: &Properties) -> Result<Vec<u8>, String> {
    let mut flags = 0u16;
    let mut tail = Writer::default();
    if let Some(value) = &properties.content_type {
        flags |= 1 << 15;
        tail.short(value)?;
    }
    if let Some(raw) = &properties.raw_headers {
        flags |= 1 << 13;
        tail.long(raw)?;
    } else if let Some(value) = &properties.headers {
        flags |= 1 << 13;
        tail.table(value)?;
    }
    if let Some(value) = properties.delivery_mode {
        flags |= 1 << 12;
        tail.u8(value);
    }
    if let Some(value) = &properties.message_id {
        flags |= 1 << 7;
        tail.short(value)?;
    }
    if let Some(value) = properties.timestamp {
        flags |= 1 << 6;
        tail.u64(value);
    }
    let mut w = Writer::default();
    w.u16(BASIC_CLASS).u16(0).u64(body_size).u16(flags);
    w.0.extend_from_slice(&tail.0);
    Ok(w.0)
}

/// Decode a basic content header payload into body size and properties.
pub fn decode_header(payload: &[u8]) -> Result<(u64, Properties), String> {
    let mut r = Reader::new(payload);
    if r.u16()? != BASIC_CLASS {
        return Err("content header for an unsupported class".into());
    }
    r.u16()?;
    let size = r.u64()?;
    let flags = r.u16()?;
    if flags & 1 != 0 {
        return Err("unsupported continued property flags".into());
    }
    let mut properties = Properties::default();
    for bit in (2..=15).rev() {
        if flags & (1 << bit) == 0 {
            continue;
        }
        match bit {
            15 => properties.content_type = Some(r.short()?),
            13 => {
                // The table is length-delimited, so a field type this codec does
                // not know only leaves `headers` undecoded; the rest still reads.
                let raw = r.long()?;
                properties.headers = decode_table(&raw).ok();
                properties.raw_headers = Some(raw);
            }
            12 => properties.delivery_mode = Some(r.u8()?),
            11 => {
                r.u8()?;
            }
            7 => properties.message_id = Some(r.short()?),
            6 => properties.timestamp = Some(r.u64()?),
            _ => {
                r.short()?;
            }
        }
    }
    r.finish()?;
    Ok((size, properties))
}

/// Append one frame to `out`.
pub fn frame(out: &mut Vec<u8>, kind: u8, channel: u16, payload: &[u8]) -> Result<(), String> {
    let len = u32::try_from(payload.len()).map_err(|_| "AMQP frame too large")?;
    out.push(kind);
    out.extend_from_slice(&channel.to_be_bytes());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(payload);
    out.push(FRAME_END);
    Ok(())
}

/// Append a method frame to `out`.
pub fn method_frame(out: &mut Vec<u8>, channel: u16, method: &Method) -> Result<(), String> {
    frame(out, METHOD, channel, &method.encode()?)
}

/// Append a method with content: the method, its header and body frames no
/// larger than `frame_max`.
pub fn content_frames(
    out: &mut Vec<u8>,
    channel: u16,
    method: &Method,
    properties: &Properties,
    body: &[u8],
    frame_max: usize,
) -> Result<(), String> {
    method_frame(out, channel, method)?;
    frame(
        out,
        HEADER,
        channel,
        &encode_header(body.len() as u64, properties)?,
    )?;
    let chunk = frame_max
        .checked_sub(8)
        .filter(|c| *c > 0)
        .ok_or("frame_max too small")?;
    for part in body.chunks(chunk) {
        frame(out, BODY, channel, part)?;
    }
    Ok(())
}

/// One TCP connection with a cancel-safe input buffer.
pub struct Wire {
    stream: TcpStream,
    input: Vec<u8>,
    limit: usize,
    /// Last time any bytes arrived.
    pub last_read: Instant,
    /// Last time any bytes were sent.
    pub last_write: Instant,
}
impl Wire {
    /// Wrap a connected stream; `limit` bounds each frame including its 8 framing bytes.
    pub fn new(stream: TcpStream, limit: usize) -> Self {
        Self {
            stream,
            input: Vec::new(),
            limit,
            last_read: Instant::now(),
            last_write: Instant::now(),
        }
    }
    /// Change the frame bound after tuning.
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
    }
    fn parse(&mut self) -> Result<Option<Frame>, String> {
        if self.input.len() >= 4 && self.input.starts_with(b"AMQP") {
            return Err(format!(
                "peer refused AMQP 0-9-1 and offered protocol header {:?}",
                &self.input[..self.input.len().min(8)]
            ));
        }
        if self.input.len() < 7 {
            return Ok(None);
        }
        let size = u32::from_be_bytes([self.input[3], self.input[4], self.input[5], self.input[6]])
            as usize;
        if size.saturating_add(8) > self.limit {
            return Err(format!(
                "AMQP frame of {size} bytes exceeds the negotiated limit of {}",
                self.limit
            ));
        }
        if self.input.len() < size + 8 {
            return Ok(None);
        }
        if self.input[7 + size] != FRAME_END {
            return Err("AMQP frame end marker missing".into());
        }
        let frame = Frame {
            kind: self.input[0],
            channel: u16::from_be_bytes([self.input[1], self.input[2]]),
            payload: self.input[7..7 + size].to_vec(),
        };
        self.input.drain(..size + 8);
        Ok(Some(frame))
    }
    /// Next frame; cancel-safe.
    pub async fn next(&mut self) -> Result<Frame, String> {
        loop {
            if let Some(frame) = self.parse()? {
                return Ok(frame);
            }
            let mut buffer = [0u8; 16384];
            let read = self
                .stream
                .read(&mut buffer)
                .await
                .map_err(|e| e.to_string())?;
            if read == 0 {
                return Err("connection closed by the server".into());
            }
            self.last_read = Instant::now();
            self.input.extend_from_slice(&buffer[..read]);
        }
    }
    /// A frame that has already arrived, without waiting.
    pub fn ready(&mut self) -> Result<Option<Frame>, String> {
        loop {
            if let Some(frame) = self.parse()? {
                return Ok(Some(frame));
            }
            let mut buffer = [0u8; 16384];
            match self.stream.try_read(&mut buffer) {
                Ok(0) => return Err("connection closed by the server".into()),
                Ok(read) => {
                    self.last_read = Instant::now();
                    self.input.extend_from_slice(&buffer[..read]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(None),
                Err(e) => return Err(e.to_string()),
            }
        }
    }
    /// Read the protocol header a client sends first (server side).
    pub async fn expect_protocol_header(&mut self) -> Result<(), String> {
        while self.input.len() < 8 {
            let mut buffer = [0u8; 64];
            let read = self
                .stream
                .read(&mut buffer)
                .await
                .map_err(|e| e.to_string())?;
            if read == 0 {
                return Err("client closed before the protocol header".into());
            }
            self.input.extend_from_slice(&buffer[..read]);
        }
        if self.input[..8] != PROTOCOL_HEADER {
            return Err("client did not request AMQP 0-9-1".into());
        }
        self.input.drain(..8);
        Ok(())
    }
    /// Write raw bytes.
    pub async fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.stream
            .write_all(bytes)
            .await
            .map_err(|e| e.to_string())?;
        self.last_write = Instant::now();
        Ok(())
    }
    /// Write one method frame.
    pub async fn send_method(&mut self, channel: u16, method: &Method) -> Result<(), String> {
        let mut out = Vec::new();
        method_frame(&mut out, channel, method)?;
        self.send(&out).await
    }
    /// Next non-heartbeat frame.
    pub async fn next_significant(&mut self) -> Result<Frame, String> {
        loop {
            let frame = self.next().await?;
            if frame.kind != HEARTBEAT {
                return Ok(frame);
            }
        }
    }
    /// Read a content header and its body frames on `channel`, up to `max_body` bytes.
    pub async fn content(
        &mut self,
        channel: u16,
        max_body: usize,
    ) -> Result<(Properties, Vec<u8>), String> {
        let header = self.next_significant().await?;
        if header.kind != HEADER || header.channel != channel {
            return Err("expected an AMQP content header".into());
        }
        let (size, properties) = decode_header(&header.payload)?;
        let size = usize::try_from(size)
            .ok()
            .filter(|size| *size <= max_body)
            .ok_or("AMQP message body exceeds the package limit")?;
        let mut body = Vec::with_capacity(size);
        while body.len() < size {
            let part = self.next_significant().await?;
            if part.kind != BODY || part.channel != channel {
                return Err("expected an AMQP content body".into());
            }
            body.extend_from_slice(&part.payload);
        }
        if body.len() != size {
            return Err("AMQP content body is longer than its header".into());
        }
        Ok((properties, body))
    }
}

/// Decode a method frame, failing for any other frame type.
pub fn method_of(frame: &Frame) -> Result<Method, String> {
    if frame.kind != METHOD {
        return Err(format!("unexpected AMQP frame type {}", frame.kind));
    }
    Method::decode(&frame.payload)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn methods_round_trip() {
        let methods = vec![
            Method::ConnectionStart {
                major: 0,
                minor: 9,
                properties: vec![
                    ("version".into(), Value::LongStr(b"4.1.0".to_vec())),
                    (
                        "capabilities".into(),
                        Value::Table(vec![("publisher_confirms".into(), Value::Bool(true))]),
                    ),
                ],
                mechanisms: "PLAIN ANONYMOUS".into(),
                locales: "en_US".into(),
            },
            Method::ConnectionTuneOk {
                channel_max: 1,
                frame_max: 131072,
                heartbeat: 30,
            },
            Method::ConnectionOpen { vhost: "/".into() },
            Method::ChannelClose(Close {
                code: 404,
                text: "NOT_FOUND".into(),
                class: 40,
                method: 10,
            }),
            Method::BasicPublish {
                exchange: "".into(),
                routing_key: "evidence".into(),
                mandatory: true,
            },
            Method::BasicReturn {
                reply: Close {
                    code: 312,
                    text: "NO_ROUTE".into(),
                    class: 60,
                    method: 40,
                },
                exchange: "".into(),
                routing_key: "x".into(),
            },
            Method::BasicNack {
                delivery_tag: 7,
                multiple: true,
                requeue: false,
            },
            Method::BasicDeliver {
                tag: "c".into(),
                delivery_tag: 9,
                redelivered: true,
                exchange: "".into(),
                routing_key: "evidence".into(),
            },
            Method::BasicCancel { tag: "c".into() },
            Method::BasicCancelOk { tag: "c".into() },
        ];
        for method in methods {
            assert_eq!(Method::decode(&method.encode().unwrap()).unwrap(), method);
        }
    }

    #[test]
    fn every_field_kind_round_trips_and_nesting_is_bounded() {
        let table: Table = vec![
            ("a".into(), Value::Bool(true)),
            ("b".into(), Value::I8(-1)),
            ("c".into(), Value::U8(1)),
            ("d".into(), Value::I16(-2)),
            ("e".into(), Value::U16(2)),
            ("f".into(), Value::I32(-3)),
            ("g".into(), Value::U32(3)),
            ("h".into(), Value::I64(-4)),
            ("i".into(), Value::F32(1.5)),
            ("j".into(), Value::F64(2.5)),
            ("k".into(), Value::Decimal(2, 314)),
            ("l".into(), Value::LongStr(b"text".to_vec())),
            ("m".into(), Value::Bytes(vec![0, 1])),
            ("n".into(), Value::Array(vec![Value::Void, Value::U8(1)])),
            ("o".into(), Value::Timestamp(5)),
            ("p".into(), Value::Table(vec![("q".into(), Value::Void)])),
        ];
        let mut w = Writer::default();
        w.table(&table).unwrap();
        assert_eq!(Reader::new(&w.0).table().unwrap(), table);

        let mut deep = Value::Void;
        for _ in 0..40 {
            deep = Value::Table(vec![("x".into(), deep)]);
        }
        let mut w = Writer::default();
        w.table(&vec![("x".into(), deep)]).unwrap();
        assert!(Reader::new(&w.0).table().is_err());
        let mut w = Writer::default();
        w.u32(3).u8(1).u8(b'z').u8(b'?');
        assert!(Reader::new(&w.0).table().is_err());
    }

    #[test]
    fn header_skips_properties_it_does_not_keep() {
        let headers: Table = vec![("kyubi-log".into(), Value::LongStr(b"l".to_vec()))];
        let properties = Properties {
            content_type: Some("application/octet-stream".into()),
            headers: Some(headers.clone()),
            raw_headers: None,
            delivery_mode: Some(2),
            message_id: Some("l:1".into()),
            timestamp: None,
        };
        let encoded = encode_header(42, &properties).unwrap();
        let received = Properties {
            raw_headers: Some(encode_table(&headers).unwrap()),
            ..properties.clone()
        };
        assert_eq!(decode_header(&encoded).unwrap(), (42, received.clone()));
        // A received header table is sent on exactly as it came.
        assert_eq!(encode_header(42, &received).unwrap(), encoded);
        // Add priority (bit 11) and timestamp (bit 6) as a broker might.
        let mut w = Writer::default();
        w.u16(60).u16(0).u64(1).u16((1 << 11) | (1 << 7) | (1 << 6));
        w.u8(5).short("id").unwrap().u64(9);
        let (_, read) = decode_header(&w.0).unwrap();
        assert_eq!(read.message_id.as_deref(), Some("id"));
        assert_eq!(read.timestamp, Some(9));
    }

    #[test]
    fn shovel_headers_decode_and_an_unknown_header_type_never_breaks_a_delivery() {
        // What RabbitMQ's Shovel adds with forward and timestamp headers on: an
        // array of tables of long strings, and a signed 64-bit time.
        let shovelled: Table = vec![
            (
                "x-shovelled".into(),
                Value::Array(vec![Value::Table(vec![
                    (
                        "shovelled-by".into(),
                        Value::LongStr(b"rabbit@plant".to_vec()),
                    ),
                    ("shovel-type".into(), Value::LongStr(b"dynamic".to_vec())),
                    ("shovel-name".into(), Value::LongStr(b"to-hub".to_vec())),
                    ("shovel-vhost".into(), Value::LongStr(b"/".to_vec())),
                    ("src-uri".into(), Value::LongStr(b"amqp://".to_vec())),
                    ("dest-uri".into(), Value::LongStr(b"amqp://hub".to_vec())),
                ])]),
            ),
            ("x-shovelled-timestamp".into(), Value::I64(1_700_000_000)),
        ];
        let properties = Properties {
            headers: Some(shovelled.clone()),
            message_id: Some("log:7".into()),
            timestamp: Some(9),
            ..Properties::default()
        };
        let (_, read) = decode_header(&encode_header(3, &properties).unwrap()).unwrap();
        assert_eq!(read.headers, Some(shovelled));
        assert_eq!(read.message_id.as_deref(), Some("log:7"));

        // A field type outside AMQP 0-9-1 and RabbitMQ's errata ('Z'): the header
        // table stays undecoded but exact, and the properties after it still read.
        let mut raw = encode_table(&vec![("a".into(), Value::U8(1))]).unwrap();
        raw.extend_from_slice(&[1, b'z', b'Z', 0, 1, 2]);
        let odd = Properties {
            raw_headers: Some(raw.clone()),
            message_id: Some("log:8".into()),
            timestamp: Some(10),
            ..Properties::default()
        };
        let encoded = encode_header(0, &odd).unwrap();
        let (_, read) = decode_header(&encoded).unwrap();
        assert_eq!(read.headers, None);
        assert_eq!(read.raw_headers, Some(raw));
        assert_eq!(
            (read.message_id.as_deref(), read.timestamp),
            (Some("log:8"), Some(10))
        );
        assert_eq!(encode_header(0, &read).unwrap(), encoded);
    }

    #[test]
    fn bodies_are_split_by_frame_max() {
        let mut out = Vec::new();
        content_frames(
            &mut out,
            1,
            &Method::BasicPublish {
                exchange: "".into(),
                routing_key: "k".into(),
                mandatory: true,
            },
            &Properties::default(),
            &vec![7u8; 10_000],
            MIN_FRAME,
        )
        .unwrap();
        // method + header + ceil(10000 / 4088) = 3 body frames
        let mut at = 0;
        let mut kinds = Vec::new();
        while at < out.len() {
            let size =
                u32::from_be_bytes([out[at + 3], out[at + 4], out[at + 5], out[at + 6]]) as usize;
            assert!(size + 8 <= MIN_FRAME);
            kinds.push(out[at]);
            at += size + 8;
        }
        assert_eq!(kinds, vec![METHOD, HEADER, BODY, BODY, BODY]);
    }
}
