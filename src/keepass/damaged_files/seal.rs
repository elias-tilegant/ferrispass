//! Puts KDBX files together out of parts that can be anything, with the right
//! checksums and keys. The password is [`PASSWORD`], and the key is derived
//! with AES-KDF and no rounds at all.

use std::io::Write as _;

use chacha20::ChaCha20;
use chacha20::cipher::{KeyIvInit as _, StreamCipher as _};
use sha2::{Digest as _, Sha256, Sha512};

pub(super) const PASSWORD: &str = "test";

/// The fields of a header: what each is, and its bytes.
pub(super) type Fields = Vec<(u8, Vec<u8>)>;
/// The parameters of a key derivation: the type, the name and the bytes.
pub(super) type Dictionary = Vec<(u8, String, Vec<u8>)>;

const SIGNATURE: [u8; 8] = [0x03, 0xd9, 0xa2, 0x9a, 0x67, 0xfb, 0x4b, 0xb5];
const MASTER_SEED: [u8; 32] = [1; 32];
const KDF_SEED: [u8; 32] = [2; 32];
const OUTER_IV: [u8; 12] = [3; 12];
const STREAM_START: [u8; 32] = [5; 32];
const CHACHA20: [u8; 16] = [
    0xd6, 0x03, 0x8a, 0x2b, 0x8b, 0x6f, 0x4c, 0xb5, 0xa5, 0x24, 0x33, 0x9a, 0x31, 0xdb, 0xb5, 0x9a,
];
const AES_KDF: [u8; 16] = [
    0xc9, 0xd9, 0xf3, 0x9a, 0x62, 0x8a, 0x44, 0x60, 0xbf, 0x74, 0x0d, 0x08, 0xc1, 0x8a, 0x4f, 0xea,
];
const ARGON2ID: [u8; 16] = [
    0x9e, 0x29, 0x8b, 0x19, 0x56, 0xdb, 0x47, 0x73, 0xb2, 0x3d, 0xfc, 0x3e, 0xc6, 0xf0, 0xa1, 0xe6,
];

fn sha256(parts: &[&[u8]]) -> Vec<u8> {
    Sha256::digest(parts.concat()).to_vec()
}

fn sha512(parts: &[&[u8]]) -> Vec<u8> {
    Sha512::digest(parts.concat()).to_vec()
}

fn hmac(key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let pad = |with: u8| -> Vec<u8> {
        let key = key.iter().chain(std::iter::repeat(&0));
        key.take(64).map(|byte| byte ^ with).collect()
    };
    let inside = sha256(&[&pad(0x36), &parts.concat()]);
    sha256(&[&pad(0x5c), &inside])
}

fn transformed_key() -> Vec<u8> {
    sha256(&[&sha256(&[&sha256(&[PASSWORD.as_bytes()])])])
}

fn encrypt(data: &[u8]) -> Vec<u8> {
    let key = sha256(&[&MASTER_SEED, &transformed_key()]);
    let mut data = data.to_vec();
    ChaCha20::new_from_slices(&key, &OUTER_IV)
        .expect("a key of 32 bytes")
        .apply_keystream(&mut data);
    data
}

const STREAM_KEY: [u8; 32] = [4; 32];

/// The number of the cipher for single values that leaves them as they are.
const PLAIN: u32 = 0;
/// The number of [`ValueCipher`].
const VALUES_IN_CHACHA20: u32 = 3;

/// What a file encrypts single values with, one after the other in the order
/// of the document. Whoever leaves out one of them gets none of the next ones
/// right.
pub(super) struct ValueCipher(ChaCha20);

impl ValueCipher {
    pub fn new() -> Self {
        let key = sha512(&[&STREAM_KEY]);
        let cipher = ChaCha20::new_from_slices(&key[..32], &key[32..44]);
        ValueCipher(cipher.expect("a key of 32 bytes"))
    }

    pub fn encrypt(&mut self, value: &[u8]) -> Vec<u8> {
        let mut value = value.to_vec();
        self.0.apply_keystream(&mut value);
        value
    }
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(data).expect("written to memory");
    encoder.finish().expect("written to memory")
}

pub(super) fn deflate(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(data).expect("written to memory");
    encoder.finish().expect("written to memory")
}

fn with_length(bytes: &[u8]) -> Vec<u8> {
    [&(bytes.len() as u32).to_le_bytes(), bytes].concat()
}

/// The fields with the length of each in 4 bytes.
fn join(fields: &Fields) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (kind, value) in fields {
        bytes.push(*kind);
        bytes.extend(with_length(value));
    }
    bytes
}

/// Parameters that ask for Argon2id with this much memory, so many passes and
/// so many lanes.
pub(super) fn argon2(memory: &[u8], passes: &[u8], lanes: &[u8]) -> Dictionary {
    vec![
        (0x42, "$UUID".into(), ARGON2ID.to_vec()),
        (0x05, "M".into(), memory.to_vec()),
        (0x05, "I".into(), passes.to_vec()),
        (0x04, "P".into(), lanes.to_vec()),
        (0x04, "V".into(), 0x13_u32.to_le_bytes().to_vec()),
        (0x42, "S".into(), KDF_SEED.to_vec()),
    ]
}

/// The parts of a KDBX 4 file with one attachment.
pub(super) struct Kdbx4 {
    pub key_derivation: Dictionary,
    pub inner_header: Fields,
    xml: Vec<u8>,
}

impl Kdbx4 {
    pub fn new(xml: Vec<u8>) -> Self {
        Kdbx4 {
            key_derivation: vec![
                (0x42, "$UUID".into(), AES_KDF.to_vec()),
                (0x05, "R".into(), 0_u64.to_le_bytes().to_vec()),
                (0x42, "S".into(), KDF_SEED.to_vec()),
            ],
            inner_header: vec![
                // Protected values stand in the XML as they are.
                (1, PLAIN.to_le_bytes().to_vec()),
                (2, STREAM_KEY.to_vec()),
                (3, b"\x01attachment".to_vec()),
                (0, vec![]),
            ],
            xml,
        }
    }

    /// The protected values in the XML went through a [`ValueCipher`].
    pub fn with_encrypted_values(mut self) -> Self {
        self.inner_header[0].1 = VALUES_IN_CHACHA20.to_le_bytes().to_vec();
        self
    }

    pub fn header(&self) -> Fields {
        let mut parameters = vec![0x00, 0x01];
        for (kind, name, value) in &self.key_derivation {
            parameters.push(*kind);
            parameters.extend(with_length(name.as_bytes()));
            parameters.extend(with_length(value));
        }
        parameters.push(0);
        vec![
            (2, CHACHA20.to_vec()),
            (3, 1_u32.to_le_bytes().to_vec()),
            (4, MASTER_SEED.to_vec()),
            (7, OUTER_IV.to_vec()),
            (11, parameters),
            (0, b"\r\n\r\n".to_vec()),
        ]
    }

    pub fn payload(&self) -> Vec<u8> {
        gzip(&[join(&self.inner_header), self.xml.clone()].concat())
    }

    pub fn seal(&self, header: &Fields, payload: &[u8]) -> Vec<u8> {
        let hmac_key = sha512(&[&MASTER_SEED, &transformed_key(), &[1]]);
        let block_key = |index: u64| sha512(&[&index.to_le_bytes(), &hmac_key]);
        let header = [&SIGNATURE[..], &[1, 0, 4, 0], &join(header)].concat();

        let mut file = header.clone();
        file.extend(sha256(&[&header]));
        file.extend(hmac(&block_key(u64::MAX), &[&header]));
        for (index, block) in [(0_u64, encrypt(payload)), (1, vec![])] {
            let block = with_length(&block);
            file.extend(hmac(&block_key(index), &[&index.to_le_bytes(), &block]));
            file.extend(block);
        }
        file
    }
}

/// The parts of a KDBX 3 file, which has its attachments in the XML.
pub(super) struct Kdbx3 {
    pub header: Fields,
    xml: Vec<u8>,
}

impl Kdbx3 {
    pub fn new(xml: Vec<u8>) -> Self {
        Kdbx3 {
            header: vec![
                (2, CHACHA20.to_vec()),
                (3, 1_u32.to_le_bytes().to_vec()),
                (4, MASTER_SEED.to_vec()),
                (5, KDF_SEED.to_vec()),
                (6, 0_u64.to_le_bytes().to_vec()),
                (7, OUTER_IV.to_vec()),
                (8, STREAM_KEY.to_vec()),
                (9, STREAM_START.to_vec()),
                (10, PLAIN.to_le_bytes().to_vec()),
                (0, b"\r\n\r\n".to_vec()),
            ],
            xml,
        }
    }

    /// The protected values in the XML went through a [`ValueCipher`].
    pub fn with_encrypted_values(mut self) -> Self {
        self.header[8].1 = VALUES_IN_CHACHA20.to_le_bytes().to_vec();
        self
    }

    pub fn payload(&self) -> Vec<u8> {
        let mut payload = STREAM_START.to_vec();
        let block = gzip(&self.xml);
        payload.extend(0_u32.to_le_bytes());
        payload.extend(sha256(&[&block]));
        payload.extend(with_length(&block));
        payload.extend(1_u32.to_le_bytes());
        payload.extend([0; 36]);
        payload
    }

    pub fn seal(&self, payload: &[u8]) -> Vec<u8> {
        let mut file = [&SIGNATURE[..], &[1, 0, 3, 0]].concat();
        for (kind, value) in &self.header {
            file.push(*kind);
            file.extend((value.len() as u16).to_le_bytes());
            file.extend(value);
        }
        file.extend(encrypt(payload));
        file
    }
}
