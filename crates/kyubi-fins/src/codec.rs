//! Bounded wire representation, independently implemented from W342/W421 descriptions.
pub(crate) const HEADER: usize = 10;
pub(crate) const MAX_FRAME: usize = 2012;
pub(crate) const MAX_WORDS: u16 = 999;
pub(crate) const MAX_BITS: u16 = MAX_WORDS * 2;
pub(crate) const TCP_PREFIX: usize = 8;
pub(crate) const TCP_COMMAND: usize = 8;
pub(crate) const MAX_TCP_BODY: usize = TCP_COMMAND + MAX_FRAME;
pub(crate) const GATEWAYS: u8 = 2; // W421 required header representation; no route management is exposed.
pub(crate) const PORT: u16 = 9600;
pub(crate) const NODE_MAX: u8 = 254;
pub(crate) const WORD_BYTES: usize = 2;
pub(crate) const BITS_PER_WORD: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Error {
    #[error("invalid FINS representation")]
    Invalid,
    #[error("response belongs to another FINS request")]
    Correlation,
    #[error("FINS end code {0:04x}")]
    End(u16),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Header {
    pub icf: u8,
    pub rsv: u8,
    pub gct: u8,
    pub dna: u8,
    pub da1: u8,
    pub da2: u8,
    pub sna: u8,
    pub sa1: u8,
    pub sa2: u8,
    pub sid: u8,
}
impl Header {
    pub fn encode(self) -> [u8; HEADER] {
        [
            self.icf, self.rsv, self.gct, self.dna, self.da1, self.da2, self.sna, self.sa1,
            self.sa2, self.sid,
        ]
    }
    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        let b: &[u8; HEADER] = b.try_into().map_err(|_| Error::Invalid)?;
        Ok(Self {
            icf: b[0],
            rsv: b[1],
            gct: b[2],
            dna: b[3],
            da1: b[4],
            da2: b[5],
            sna: b[6],
            sa1: b[7],
            sa2: b[8],
            sid: b[9],
        })
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Memory,
    Data,
    Status,
}
impl Command {
    pub fn bytes(self) -> [u8; 2] {
        match self {
            Self::Memory => [1, 1],
            Self::Data => [5, 1],
            Self::Status => [6, 1],
        }
    }
}
pub(crate) fn request(
    header: Header,
    command: Command,
    parameters: &[u8],
) -> Result<Vec<u8>, Error> {
    if header.icf != 0x80 || header.rsv != 0 || parameters.len() + HEADER + 2 > MAX_FRAME {
        return Err(Error::Invalid);
    }
    let mut bytes = header.encode().to_vec();
    bytes.extend(command.bytes());
    bytes.extend(parameters);
    Ok(bytes)
}
pub(crate) fn response(bytes: &[u8], sent: Header, command: Command) -> Result<&[u8], Error> {
    if !(HEADER + 4..=MAX_FRAME).contains(&bytes.len()) {
        return Err(Error::Invalid);
    }
    let header = Header::decode(&bytes[..HEADER])?;
    if header.sid != sent.sid
        || [header.dna, header.da1, header.da2] != [sent.sna, sent.sa1, sent.sa2]
        || [header.sna, header.sa1, header.sa2] != [sent.dna, sent.da1, sent.da2]
        || bytes[HEADER..HEADER + 2] != command.bytes()
    {
        return Err(Error::Correlation);
    }
    if header.icf & !0x80 != 0x40 || header.rsv != 0 {
        return Err(Error::Invalid);
    }
    let end = u16::from_be_bytes([bytes[HEADER + 2], bytes[HEADER + 3]]);
    if end != 0 {
        return Err(Error::End(end));
    }
    Ok(&bytes[HEADER + 4..])
}
pub(crate) fn tcp_frame(command: u32, data: &[u8]) -> Result<Vec<u8>, Error> {
    if data.len() > MAX_FRAME {
        return Err(Error::Invalid);
    }
    let mut bytes = b"FINS".to_vec();
    bytes.extend(((TCP_COMMAND + data.len()) as u32).to_be_bytes());
    bytes.extend(command.to_be_bytes());
    bytes.extend(0u32.to_be_bytes());
    bytes.extend(data);
    Ok(bytes)
}
pub(crate) fn tcp_length(prefix: &[u8; TCP_PREFIX]) -> Result<usize, Error> {
    if &prefix[..4] != b"FINS" {
        return Err(Error::Invalid);
    }
    let len = u32::from_be_bytes([prefix[4], prefix[5], prefix[6], prefix[7]]) as usize;
    if !(TCP_COMMAND..=MAX_TCP_BODY).contains(&len) {
        return Err(Error::Invalid);
    }
    Ok(len)
}
pub(crate) fn tcp_data(body: &[u8], command: u32) -> Result<&[u8], Error> {
    if !(TCP_COMMAND..=MAX_TCP_BODY).contains(&body.len())
        || body[..4] != command.to_be_bytes()
        || body[4..8] != [0, 0, 0, 0]
    {
        return Err(Error::Invalid);
    }
    Ok(&body[TCP_COMMAND..])
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use proptest::prelude::*;
    proptest! {
        #[test]
        fn header_roundtrip(bytes in any::<[u8;HEADER]>()) {prop_assert_eq!(Header::decode(&bytes).unwrap().encode(),bytes);}
        #[test]
        fn tcp_roundtrip(command in any::<u32>(),data in prop::collection::vec(any::<u8>(),0..=MAX_FRAME)){
            let frame=tcp_frame(command,&data).unwrap();let prefix=frame[..TCP_PREFIX].try_into().unwrap();
            prop_assert_eq!(tcp_length(&prefix).unwrap(),frame.len()-TCP_PREFIX);
            prop_assert_eq!(tcp_data(&frame[TCP_PREFIX..],command).unwrap(),data);
        }
    }
    #[test]
    fn advertised_wire_lengths_are_bounded() {
        assert!(tcp_length(b"FINS\xff\xff\xff\xff").is_err());
        assert!(Header::decode(&[0; HEADER - 1]).is_err());
    }
}
