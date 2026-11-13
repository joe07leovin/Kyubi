//! SCRAM-SHA-256 (RFC 5802 / RFC 7677) for MongoDB `saslStart`/`saslContinue`, with
//! HMAC and PBKDF2 written over SHA-256. SASLprep is the identity for printable ASCII,
//! so names and passwords outside printable ASCII are refused instead of being prepared.
use sha2::{Digest, Sha256};

/// Lowest iteration count accepted from a server (RFC 7677 recommends 4096).
pub const MINIMUM_ITERATIONS: u32 = 4096;
type Key = [u8; 32];

fn sha256(data: &[u8]) -> Key {
    Sha256::digest(data).into()
}

/// HMAC-SHA-256 (RFC 2104).
pub fn hmac(key: &[u8], message: &[u8]) -> Key {
    let mut block = [0_u8; 64];
    if key.len() > block.len() {
        block[..32].copy_from_slice(&sha256(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(block.map(|byte| byte ^ 0x36));
    inner.update(message);
    let mut outer = Sha256::new();
    outer.update(block.map(|byte| byte ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

/// PBKDF2-HMAC-SHA-256 with one 32-byte output block (RFC 8018).
pub fn pbkdf2(password: &[u8], salt: &[u8], iterations: u32) -> Key {
    let mut first = salt.to_vec();
    first.extend_from_slice(&1_u32.to_be_bytes());
    let mut block = hmac(password, &first);
    let mut out = block;
    for _ in 1..iterations {
        block = hmac(password, &block);
        for (sum, byte) in out.iter_mut().zip(block) {
            *sum ^= byte;
        }
    }
    out
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard padded base64.
pub fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let triple = chunk.iter().enumerate().fold(0_u32, |acc, (index, byte)| {
            acc | u32::from(*byte) << (16 - 8 * index)
        });
        for index in 0..4 {
            if index <= chunk.len() {
                out.push(char::from(
                    ALPHABET[(triple >> (18 - 6 * index)) as usize & 63],
                ));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Decode standard padded base64.
pub fn unbase64(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(4) {
        return Err("SCRAM base64 has an invalid length".into());
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for chunk in text.as_bytes().chunks(4) {
        let padding = chunk.iter().rev().take_while(|byte| **byte == b'=').count();
        if padding > 2 {
            return Err("SCRAM base64 has invalid padding".into());
        }
        let mut triple = 0_u32;
        for (index, byte) in chunk.iter().enumerate() {
            let value = if index >= 4 - padding {
                0
            } else {
                ALPHABET
                    .iter()
                    .position(|letter| letter == byte)
                    .ok_or("SCRAM base64 has an invalid character")?
            };
            triple |= u32::try_from(value).map_err(|_| "base64")? << (18 - 6 * index);
        }
        let bytes = triple.to_be_bytes();
        out.extend_from_slice(&bytes[1..4 - padding]);
    }
    Ok(out)
}

/// Refuse what SASLprep would change or prohibit; printable ASCII passes unchanged.
pub fn prepared(text: &str, what: &str) -> Result<(), String> {
    if text.is_empty() || !text.bytes().all(|byte| (0x20..=0x7e).contains(&byte)) {
        return Err(format!(
            "The {what} must be non-empty printable ASCII for SCRAM-SHA-256 (SASLprep beyond ASCII is not implemented)"
        ));
    }
    Ok(())
}

fn attributes(message: &str) -> impl Iterator<Item = (&str, &str)> {
    message.split(',').filter_map(|part| part.split_once('='))
}
fn attribute<'a>(message: &'a str, name: &str) -> Option<&'a str> {
    attributes(message)
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

/// Keys derived from a password, as a server stores them.
pub struct Verifier {
    /// Salt announced to the client.
    pub salt: Vec<u8>,
    /// Iteration count announced to the client.
    pub iterations: u32,
    stored_key: Key,
    server_key: Key,
}
impl Verifier {
    /// Derive the stored and server keys.
    pub fn new(password: &str, salt: Vec<u8>, iterations: u32) -> Self {
        let salted = pbkdf2(password.as_bytes(), &salt, iterations);
        Self {
            stored_key: sha256(&hmac(&salted, b"Client Key")),
            server_key: hmac(&salted, b"Server Key"),
            salt,
            iterations,
        }
    }
}

/// The client's side of one exchange.
pub struct Client {
    bare: String,
    nonce: String,
}
impl Client {
    /// Start an exchange; returns the client state and the client-first message.
    pub fn start(username: &str, nonce: &str) -> Result<(Self, String), String> {
        prepared(username, "username")?;
        let name = username.replace('=', "=3D").replace(',', "=2C");
        let bare = format!("n={name},r={nonce}");
        let message = format!("n,,{bare}");
        Ok((
            Self {
                bare,
                nonce: nonce.to_owned(),
            },
            message,
        ))
    }
    /// Answer the server-first message; returns client-final and the expected server signature.
    pub fn answer(&self, password: &str, server_first: &str) -> Result<(String, Key), String> {
        prepared(password, "password")?;
        let invalid = || "MongoDB sent an invalid SCRAM challenge".to_owned();
        if attribute(server_first, "m").is_some() {
            return Err(invalid());
        }
        let nonce = attribute(server_first, "r").ok_or_else(invalid)?;
        if !nonce.starts_with(&self.nonce) || nonce.len() == self.nonce.len() {
            return Err("MongoDB SCRAM nonce does not extend the client nonce".into());
        }
        let salt = unbase64(attribute(server_first, "s").ok_or_else(invalid)?)?;
        let iterations: u32 = attribute(server_first, "i")
            .and_then(|count| count.parse().ok())
            .ok_or_else(invalid)?;
        if iterations < MINIMUM_ITERATIONS {
            return Err(format!(
                "MongoDB asked for {iterations} SCRAM iterations; at least {MINIMUM_ITERATIONS} are required"
            ));
        }
        let salted = zeroize::Zeroizing::new(pbkdf2(password.as_bytes(), &salt, iterations));
        let client_key = zeroize::Zeroizing::new(hmac(salted.as_slice(), b"Client Key"));
        let without_proof = format!("c=biws,r={nonce}");
        let auth = format!("{},{server_first},{without_proof}", self.bare);
        let signature = hmac(&sha256(client_key.as_slice()), auth.as_bytes());
        let proof: Vec<u8> = client_key
            .iter()
            .zip(signature)
            .map(|(key, sign)| key ^ sign)
            .collect();
        let server_signature = hmac(&hmac(salted.as_slice(), b"Server Key"), auth.as_bytes());
        Ok((
            format!("{without_proof},p={}", base64(&proof)),
            server_signature,
        ))
    }
}

/// Check the server-final message against the expected server signature.
pub fn verify_server(server_final: &str, expected: &Key) -> Result<(), String> {
    if let Some(error) = attribute(server_final, "e") {
        return Err(format!(
            "MongoDB refused the SCRAM proof: {}",
            error.replace(char::is_control, " ")
        ));
    }
    let signature = attribute(server_final, "v")
        .map(unbase64)
        .transpose()?
        .ok_or("MongoDB sent no SCRAM server signature")?;
    if signature != expected {
        return Err(
            "MongoDB SCRAM server signature does not match; the server is not trusted".into(),
        );
    }
    Ok(())
}

/// The server's side of one exchange (simulator).
pub struct Server {
    bare: String,
    first: String,
    nonce: String,
}
impl Server {
    /// Read client-first; returns the user name, the state and the server-first message.
    pub fn start(
        client_first: &str,
        verifier: &Verifier,
        server_nonce: &str,
    ) -> Result<(String, Self, String), String> {
        let bare = client_first
            .strip_prefix("n,,")
            .ok_or("SCRAM channel binding is not supported")?;
        let name = attribute(bare, "n")
            .ok_or("SCRAM client-first has no user")?
            .replace("=2C", ",")
            .replace("=3D", "=");
        let client_nonce = attribute(bare, "r").ok_or("SCRAM client-first has no nonce")?;
        let nonce = format!("{client_nonce}{server_nonce}");
        let first = format!(
            "r={nonce},s={},i={}",
            base64(&verifier.salt),
            verifier.iterations
        );
        Ok((
            name,
            Self {
                bare: bare.to_owned(),
                first: first.clone(),
                nonce,
            },
            first,
        ))
    }
    /// Verify client-final; returns server-final on success.
    pub fn finish(&self, client_final: &str, verifier: &Verifier) -> Result<String, String> {
        let (without_proof, proof) = client_final
            .rsplit_once(",p=")
            .ok_or("SCRAM client-final has no proof")?;
        if attribute(without_proof, "r") != Some(self.nonce.as_str()) {
            return Err("SCRAM nonce mismatch".into());
        }
        let auth = format!("{},{},{without_proof}", self.bare, self.first);
        let signature = hmac(&verifier.stored_key, auth.as_bytes());
        let client_key: Vec<u8> = unbase64(proof)?
            .iter()
            .zip(signature)
            .map(|(proof, sign)| proof ^ sign)
            .collect();
        if client_key.len() != 32 || sha256(&client_key) != verifier.stored_key {
            return Err("SCRAM proof is wrong".into());
        }
        Ok(format!(
            "v={}",
            base64(&hmac(&verifier.server_key, auth.as_bytes()))
        ))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn rfc7677_vector_and_simulated_server_agree() {
        let (client, first) = Client::start("user", "rOprNGfwEbeRWgbNEkqO").unwrap();
        assert_eq!(first, "n,,n=user,r=rOprNGfwEbeRWgbNEkqO");
        let server_first = "r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=4096";
        let (last, expected) = client.answer("pencil", server_first).unwrap();
        assert_eq!(
            last,
            "c=biws,r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,p=dHzbZapWIk4jUhN+Ute9ytag9zjfMHgsqmmiz7AndVQ="
        );
        verify_server("v=6rriTRBi23WpRR/wtup+mMhUZUn/dB5nLTJRsjl95G4=", &expected).unwrap();
        assert!(verify_server("v=AAAA", &expected).is_err());

        let verifier = Verifier::new(
            "pencil",
            unbase64("W22ZaJ0SNY7soEsUEjb6gQ==").unwrap(),
            4096,
        );
        let (name, server, challenge) =
            Server::start(&first, &verifier, "%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0").unwrap();
        assert_eq!((name.as_str(), challenge.as_str()), ("user", server_first));
        let signed = server.finish(&last, &verifier).unwrap();
        verify_server(&signed, &expected).unwrap();
        let (wrong, _) = client.answer("pencil2", server_first).unwrap();
        assert!(server.finish(&wrong, &verifier).is_err());
    }

    #[test]
    fn weak_or_unprepared_input_is_refused() {
        let (client, _) = Client::start("a=b,c", "nonce").unwrap();
        assert!(client.bare.starts_with("n=a=3Db=2Cc,"));
        assert!(
            client
                .answer("pw", "r=nonceX,s=AAAA,i=100")
                .unwrap_err()
                .contains("iterations")
        );
        assert!(client.answer("pw", "r=other,s=AAAA,i=4096").is_err());
        assert!(client.answer("pässword", "r=nonceX,s=AAAA,i=4096").is_err());
        assert!(Client::start("", "n").is_err());
        assert_eq!(base64(b"any carnal pleas"), "YW55IGNhcm5hbCBwbGVhcw==");
        assert_eq!(
            unbase64("YW55IGNhcm5hbCBwbGVhcw==").unwrap(),
            b"any carnal pleas"
        );
        assert_eq!(unbase64("YW55").unwrap(), b"any");
        assert!(unbase64("YW5").is_err());
    }
}
