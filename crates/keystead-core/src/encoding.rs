//! How bytes travel in JSON, and how signed messages are built.

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Bytes that travel as unpadded base64url text.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bytes(pub Vec<u8>);

impl Bytes {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }

    /// As it's written in JSON: unpadded base64url, for a header too.
    pub fn to_base64(&self) -> String {
        URL_SAFE_NO_PAD.encode(&self.0)
    }
}

impl From<Vec<u8>> for Bytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

/// Shows only the length, so ciphertexts and keys never end up in logs.
impl fmt::Debug for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bytes({} bytes)", self.0.len())
    }
}

impl Serialize for Bytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&URL_SAFE_NO_PAD.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BytesVisitor;

        impl serde::de::Visitor<'_> for BytesVisitor {
            type Value = Bytes;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("unpadded base64url text")
            }

            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Bytes, E> {
                URL_SAFE_NO_PAD.decode(text).map(Bytes).map_err(E::custom)
            }
        }

        deserializer.deserialize_str(BytesVisitor)
    }
}

/// A 32-byte public key, as unpadded base64url text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Key32(pub [u8; 32]);

impl fmt::Debug for Key32 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key32({})", URL_SAFE_NO_PAD.encode(self.0))
    }
}

impl Serialize for Key32 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut buf = [0u8; 43];
        let len = URL_SAFE_NO_PAD
            .encode_slice(self.0, &mut buf)
            .expect("32 bytes in unpadded base64url is 43 bytes");
        let text = std::str::from_utf8(&buf[..len]).expect("base64url is ASCII");
        serializer.serialize_str(text)
    }
}

impl<'de> Deserialize<'de> for Key32 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Key32Visitor;

        impl serde::de::Visitor<'_> for Key32Visitor {
            type Value = Key32;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a 32-byte key in unpadded base64url")
            }

            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Key32, E> {
                let mut buf = [0u8; 36];
                match URL_SAFE_NO_PAD.decode_slice(text, &mut buf) {
                    Ok(32) => {
                        let mut key = [0u8; 32];
                        key.copy_from_slice(&buf[..32]);
                        Ok(Key32(key))
                    }
                    Ok(_) | Err(base64::DecodeSliceError::OutputSliceTooSmall) => {
                        Err(E::custom("expected a 32-byte key"))
                    }
                    Err(base64::DecodeSliceError::DecodeError(err)) => Err(E::custom(err)),
                }
            }
        }

        deserializer.deserialize_str(Key32Visitor)
    }
}

/// Builds a [`transcript`] into a single pre-sized buffer without intermediate part
/// allocations.
pub struct TranscriptWriter(Vec<u8>);

impl TranscriptWriter {
    pub fn with_capacity(domain: &str, capacity: usize) -> Self {
        let mut out = Vec::with_capacity(capacity.max(4 + domain.len()));
        out.extend_from_slice(&(domain.len() as u32).to_be_bytes());
        out.extend_from_slice(domain.as_bytes());
        Self(out)
    }

    pub fn part(&mut self, bytes: &[u8]) {
        self.0
            .extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        self.0.extend_from_slice(bytes);
    }

    pub fn part_iter(&mut self, len: usize, bytes: impl IntoIterator<Item = u8>) {
        self.0.extend_from_slice(&(len as u32).to_be_bytes());
        let start = self.0.len();
        self.0.extend(bytes);
        debug_assert_eq!(self.0.len() - start, len);
    }

    pub fn u32(&mut self, value: u32) {
        self.part(&value.to_be_bytes());
    }

    pub fn finish(self) -> Vec<u8> {
        self.0
    }
}

/// Builds the exact bytes that get signed or bound as associated data: a domain string,
/// then each part, every one prefixed with its length as a 4-byte big-endian number.
/// The prefixes mean different splits of the same bytes can never collide.
pub fn transcript(domain: &str, parts: &[&[u8]]) -> Vec<u8> {
    let capacity = 4 + domain.len() + parts.iter().map(|part| 4 + part.len()).sum::<usize>();
    let mut out = TranscriptWriter::with_capacity(domain, capacity);
    for &part in parts {
        out.part(part);
    }
    out.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_unpadded_base64url() {
        let json = serde_json::to_string(&Bytes(vec![0xfb, 0xff])).unwrap();
        assert_eq!(json, "\"-_8\"");
        assert_eq!(
            serde_json::from_str::<Bytes>(&json).unwrap().0,
            [0xfb, 0xff]
        );
    }

    #[test]
    fn key32_rejects_the_wrong_length() {
        assert!(serde_json::from_str::<Key32>("\"AAAA\"").is_err());
    }

    #[test]
    fn transcript_separates_parts() {
        assert_ne!(
            transcript("d", &[b"ab", b"c"]),
            transcript("d", &[b"a", b"bc"])
        );
    }
}
