//! TLS 1.0 / RSA / AES128-CBC-SHA, only for the emulated phone. Never attach a network listener.
//! Modern upstream TLS and its certificate checks remain in `https`.
//! The network-attacker boundary of RUSTSEC-2023-0071 is absent here: the peer is in-process.
#![forbid(unsafe_code)]

use std::sync::Arc;
use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit, block_padding::NoPadding};
use ctutils::CtEq;
use hmac::{Hmac, KeyInit, Mac};
use md5::Md5;
use rsa::PrivateKey;
use sha1::{Digest, Sha1};
use zeroize::{Zeroize, Zeroizing};

const PLAIN: usize = 1 << 14;
const ENCRYPTED: usize = PLAIN + 2048;
const HANDSHAKE: usize = 64 * 1024;
type Result<T, E = Alert> = std::result::Result<T, E>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Alert(pub u8);
const UNEXPECTED: Alert = Alert(10);
const BAD_MAC: Alert = Alert(20);
const FAILURE: Alert = Alert(40);
const DECODE: Alert = Alert(50);
const VERSION: Alert = Alert(70);
const INTERNAL: Alert = Alert(80);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase { Hello, Key, Change, Finished, Open, Closed }

struct Cipher {
    mac: [u8; 20],
    key: [u8; 16],
    iv: [u8; 16],
    sequence: u64,
}

impl Drop for Cipher {
    fn drop(&mut self) { self.mac.zeroize(); self.key.zeroize(); self.iv.zeroize(); }
}

impl Cipher {
    fn tag(&mut self, kind: u8, data: &[u8]) -> Result<[u8; 20]> {
        let sequence = self.sequence.to_be_bytes();
        self.sequence = self.sequence.checked_add(1).ok_or(INTERNAL)?;
        let length = u16::try_from(data.len()).map_err(|_| DECODE)?.to_be_bytes();
        sha1_mac(&self.mac, &[&sequence, &[kind, 3, 1], &length, data])
    }

    fn seal(&mut self, kind: u8, data: &mut Vec<u8>) -> Result<()> {
        let tag = self.tag(kind, data)?;
        data.extend_from_slice(&tag);
        let padding = 16 - data.len() % 16;
        data.resize(data.len() + padding, (padding - 1) as u8);
        let length = data.len();
        cbc::Encryptor::<aes::Aes128>::new(&self.key.into(), &self.iv.into())
            .encrypt_padded::<NoPadding>(data, length).map_err(|_| INTERNAL)?;
        self.iv.copy_from_slice(data.get(length - 16..).ok_or(INTERNAL)?);
        Ok(())
    }

    fn open(&mut self, kind: u8, data: &mut Vec<u8>) -> Result<()> {
        if data.is_empty() || data.len() % 16 != 0 { return Err(BAD_MAC); }
        let next: [u8; 16] = data[data.len() - 16..].try_into().map_err(|_| BAD_MAC)?;
        cbc::Decryptor::<aes::Aes128>::new(&self.key.into(), &self.iv.into())
            .decrypt_padded::<NoPadding>(data).map_err(|_| BAD_MAC)?;
        self.iv = next;
        let padding_byte = *data.last().ok_or(BAD_MAC)?;
        let padding = usize::from(padding_byte) + 1;
        let end = data.len().checked_sub(padding).filter(|n| *n >= 20).ok_or(BAD_MAC)?;
        let expected_padding = [padding_byte; 256];
        if !bool::from(data[end..].ct_eq(&expected_padding[..padding])) { return Err(BAD_MAC); }
        let message = end - 20;
        if message > PLAIN { return Err(BAD_MAC); }
        let tag = self.tag(kind, &data[..message])?;
        if !bool::from(tag.as_slice().ct_eq(&data[message..end])) { return Err(BAD_MAC); }
        data.truncate(message);
        Ok(())
    }
}

fn sha1_mac(key: &[u8], parts: &[&[u8]]) -> Result<[u8; 20]> {
    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(key).map_err(|_| INTERNAL)?;
    for part in parts { mac.update(part); }
    Ok(mac.finalize().into_bytes().into())
}

fn md5_mac(key: &[u8], parts: &[&[u8]]) -> Result<[u8; 16]> {
    let mut mac = <Hmac<Md5> as KeyInit>::new_from_slice(key).map_err(|_| INTERNAL)?;
    for part in parts { mac.update(part); }
    Ok(mac.finalize().into_bytes().into())
}

fn expand<const N: usize>(key: &[u8], label: &[u8], seed: &[u8], output: &mut [u8], xor: bool,
    mac: fn(&[u8], &[&[u8]]) -> Result<[u8; N]>) -> Result<()> {
    let mut a = mac(key, &[label, seed])?;
    for piece in output.chunks_mut(N) {
        let block = mac(key, &[&a, label, seed])?;
        for (out, byte) in piece.iter_mut().zip(block) {
            if xor { *out ^= byte; } else { *out = byte; }
        }
        a = mac(key, &[&a])?;
    }
    Ok(())
}

fn prf(secret: &[u8], label: &[u8], seed: &[u8], output: &mut [u8]) -> Result<()> {
    let half = secret.len().div_ceil(2);
    expand(&secret[..half], label, seed, output, false, md5_mac)?;
    expand(&secret[secret.len() - half..], label, seed, output, true, sha1_mac)
}

/// One record in, one plaintext piece out. Output must be drained before feeding more input.
/// Both directions are bounded even if the caller supplies an arbitrarily large byte slice.
pub(crate) struct Connection {
    key: Arc<PrivateKey>,
    certificate: Arc<[u8]>,
    phase: Phase,
    record: Vec<u8>,
    handshake: Vec<u8>,
    output: Vec<u8>,
    sent: usize,
    plain: Vec<u8>,
    consumed: usize,
    client_version: [u8; 2],
    randoms: [u8; 64],
    master: Zeroizing<[u8; 48]>,
    md5: Md5,
    sha1: Sha1,
    read: Option<Cipher>,
    write: Option<Cipher>,
    reading: bool,
    writing: bool,
}

impl Connection {
    pub fn new(key: Arc<PrivateKey>, certificate: Arc<[u8]>) -> Result<Self> {
        if certificate.len() > PLAIN - 10 { return Err(INTERNAL); }
        let mut randoms = [0; 64];
        getrandom::fill(&mut randoms[32..]).map_err(|_| INTERNAL)?;
        Ok(Self { key, certificate, phase: Phase::Hello, record: vec![], handshake: vec![],
            output: vec![], sent: 0, plain: vec![], consumed: 0, client_version: [3, 1], randoms,
            master: Zeroizing::new([0; 48]), md5: Md5::new(), sha1: Sha1::new(),
            read: None, write: None, reading: false, writing: false })
    }

    pub fn outgoing(&self) -> &[u8] { &self.output[self.sent..] }
    pub fn sent(&mut self, count: usize) {
        self.sent += count.min(self.outgoing().len());
        if self.sent == self.output.len() { self.output.clear(); self.sent = 0; }
    }
    pub fn plaintext(&self) -> &[u8] { &self.plain[self.consumed..] }
    pub fn consumed(&mut self, count: usize) {
        self.consumed += count.min(self.plaintext().len());
        if self.consumed == self.plain.len() { self.plain.clear(); self.consumed = 0; }
    }
    pub fn is_open(&self) -> bool { self.phase == Phase::Open }
    pub fn is_closed(&self) -> bool { self.phase == Phase::Closed }

    pub fn feed(&mut self, input: &[u8]) -> Result<usize> {
        if self.phase == Phase::Closed { return Err(UNEXPECTED); }
        if !self.outgoing().is_empty() || !self.plaintext().is_empty() { return Ok(0); }
        match self.feed_record(input) {
            Ok(n) => Ok(n),
            Err(alert) => { self.phase = Phase::Closed; let _ = self.emit(21, &[2, alert.0]); Err(alert) }
        }
    }

    fn feed_record(&mut self, input: &[u8]) -> Result<usize> {
        let mut used = 0;
        while used < input.len() {
            let needed = if self.record.len() < 5 { 5 } else {
                5 + usize::from(u16::from_be_bytes([self.record[3], self.record[4]]))
            };
            let count = (needed - self.record.len()).min(input.len() - used);
            self.record.extend_from_slice(&input[used..used + count]);
            used += count;
            if self.record.len() < 5 { continue; }
            if self.record[1..3] != [3, 1] { return Err(VERSION); }
            let length = usize::from(u16::from_be_bytes([self.record[3], self.record[4]]));
            if length > if self.reading { ENCRYPTED } else { PLAIN } { return Err(DECODE); }
            if self.record.len() < 5 + length { continue; }
            let mut record = std::mem::take(&mut self.record);
            let kind = record[0];
            record.drain(..5);
            if self.reading { self.read.as_mut().ok_or(INTERNAL)?.open(kind, &mut record)?; }
            self.process(kind, record)?;
            break;
        }
        Ok(used)
    }

    fn process(&mut self, kind: u8, data: Vec<u8>) -> Result<()> {
        match kind {
            20 if self.phase == Phase::Change && data == [1] && self.handshake.is_empty() => {
                self.reading = true; self.phase = Phase::Finished;
            }
            21 => {
                if data.is_empty() || data.len() % 2 != 0 { return Err(DECODE); }
                for alert in data.chunks_exact(2) {
                    if alert[1] == 0 { self.close()?; break; }
                    if alert[0] == 2 { self.phase = Phase::Closed; break; }
                    if alert[0] != 1 { return Err(DECODE); }
                }
            }
            22 => {
                if self.handshake.len() + data.len() > HANDSHAKE { return Err(DECODE); }
                self.handshake.extend_from_slice(&data);
                while self.handshake.len() >= 4 {
                    let size = u24(&self.handshake[1..4]) + 4;
                    if size > HANDSHAKE { return Err(DECODE); }
                    if self.handshake.len() < size { break; }
                    let rest = self.handshake.split_off(size);
                    let message = std::mem::replace(&mut self.handshake, rest);
                    self.message(&message)?;
                    if !self.output.is_empty() && !self.handshake.is_empty() { return Err(UNEXPECTED); }
                }
            }
            23 if self.phase == Phase::Open => { self.plain = data; }
            _ => return Err(UNEXPECTED),
        }
        Ok(())
    }

    fn transcript(&mut self, message: &[u8]) { self.md5.update(message); self.sha1.update(message); }

    fn message(&mut self, message: &[u8]) -> Result<()> {
        let body = message.get(4..).ok_or(DECODE)?;
        match (self.phase, message.first().copied()) {
            (Phase::Hello, Some(1)) => {
                let mut hello = Cursor(body);
                self.client_version.copy_from_slice(hello.take(2)?);
                if self.client_version < [3, 1] { return Err(VERSION); }
                self.randoms[..32].copy_from_slice(hello.take(32)?);
                let session = usize::from(hello.byte()?);
                if session > 32 { return Err(DECODE); }
                hello.take(session)?;
                let suites = hello.vector()?;
                if suites.len() % 2 != 0 || !suites.chunks_exact(2).any(|s| s == [0, 0x2f]) { return Err(FAILURE); }
                let mut renegotiation = suites.chunks_exact(2).any(|s| s == [0, 0xff]);
                let count = usize::from(hello.byte()?);
                if !hello.take(count)?.contains(&0) { return Err(FAILURE); }
                if !hello.0.is_empty() {
                    let mut extensions = Cursor(hello.vector()?);
                    while !extensions.0.is_empty() {
                        let kind = extensions.take(2)?;
                        let value = extensions.vector()?;
                        if kind == [0xff, 1] {
                            if value != [0] { return Err(FAILURE); }
                            renegotiation = true;
                        }
                    }
                }
                if !hello.0.is_empty() { return Err(DECODE); }
                self.transcript(message);
                let mut answer = vec![3, 1];
                answer.extend_from_slice(&self.randoms[32..]);
                answer.extend_from_slice(&[0, 0, 0x2f, 0]);
                if renegotiation { answer.extend_from_slice(&[0, 5, 0xff, 1, 0, 1, 0]); }
                self.send_handshake(2, &answer)?;
                let mut certificate = Vec::with_capacity(self.certificate.len() + 6);
                put24(&mut certificate, self.certificate.len() + 3)?;
                put24(&mut certificate, self.certificate.len())?;
                certificate.extend_from_slice(&self.certificate);
                self.send_handshake(11, &certificate)?;
                self.send_handshake(14, &[])?;
                self.phase = Phase::Key;
            }
            (Phase::Key, Some(16)) => {
                let mut exchange = Cursor(body);
                let ciphertext = exchange.vector()?;
                if !exchange.0.is_empty() { return Err(DECODE); }
                let mut premaster = Zeroizing::new([0u8; 48]);
                getrandom::fill(premaster.as_mut()).map_err(|_| INTERNAL)?;
                // Invalid RSA plaintext follows the same Finished validation with a random secret.
                if let Ok(mut decoded) = self.key.pkcs1v15_decrypt(ciphertext) {
                    if decoded.len() == 48 && decoded[..2] == self.client_version { premaster.copy_from_slice(&decoded); }
                    decoded.zeroize();
                }
                prf(premaster.as_ref(), b"master secret", &self.randoms, self.master.as_mut())?;
                let mut seed = self.randoms;
                seed[..32].copy_from_slice(&self.randoms[32..]);
                seed[32..].copy_from_slice(&self.randoms[..32]);
                let mut block = Zeroizing::new([0; 104]);
                prf(self.master.as_ref(), b"key expansion", &seed, block.as_mut())?;
                self.read = Some(Cipher { mac: block[..20].try_into().map_err(|_| INTERNAL)?, key: block[40..56].try_into().map_err(|_| INTERNAL)?, iv: block[72..88].try_into().map_err(|_| INTERNAL)?, sequence: 0 });
                self.write = Some(Cipher { mac: block[20..40].try_into().map_err(|_| INTERNAL)?, key: block[56..72].try_into().map_err(|_| INTERNAL)?, iv: block[88..104].try_into().map_err(|_| INTERNAL)?, sequence: 0 });
                self.transcript(message);
                self.phase = Phase::Change;
            }
            (Phase::Finished, Some(20)) => {
                let expected = self.finished(b"client finished")?;
                if !bool::from(expected.as_slice().ct_eq(body)) { return Err(FAILURE); }
                self.transcript(message);
                self.emit(20, &[1])?;
                self.writing = true;
                let answer = self.finished(b"server finished")?;
                self.send_handshake(20, &answer)?;
                self.phase = Phase::Open;
            }
            _ => return Err(UNEXPECTED),
        }
        Ok(())
    }

    fn finished(&self, label: &[u8]) -> Result<[u8; 12]> {
        let mut hash = [0; 36];
        hash[..16].copy_from_slice(&self.md5.clone().finalize());
        hash[16..].copy_from_slice(&self.sha1.clone().finalize());
        let mut answer = [0; 12];
        prf(self.master.as_ref(), label, &hash, &mut answer)?;
        Ok(answer)
    }

    fn send_handshake(&mut self, kind: u8, body: &[u8]) -> Result<()> {
        let mut message = vec![kind];
        put24(&mut message, body.len())?;
        message.extend_from_slice(body);
        self.transcript(&message);
        for piece in message.chunks(PLAIN) { self.emit(22, piece)?; }
        Ok(())
    }

    fn emit(&mut self, kind: u8, data: &[u8]) -> Result<()> {
        if data.len() > PLAIN { return Err(INTERNAL); }
        let mut payload = data.to_vec();
        if self.writing { self.write.as_mut().ok_or(INTERNAL)?.seal(kind, &mut payload)?; }
        self.output.extend_from_slice(&[kind, 3, 1]);
        self.output.extend_from_slice(&u16::try_from(payload.len()).map_err(|_| INTERNAL)?.to_be_bytes());
        self.output.extend_from_slice(&payload);
        Ok(())
    }

    pub fn send(&mut self, data: &[u8]) -> Result<usize> {
        if !self.is_open() || !self.outgoing().is_empty() { return Ok(0); }
        let count = data.len().min(PLAIN);
        if count > 0 { self.emit(23, &data[..count])?; }
        Ok(count)
    }

    pub fn close(&mut self) -> Result<()> {
        if self.phase != Phase::Closed { self.emit(21, &[1, 0])?; self.phase = Phase::Closed; }
        Ok(())
    }
}

struct Cursor<'a>(&'a [u8]);
impl<'a> Cursor<'a> {
    fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(size).ok_or(DECODE)?;
        self.0 = tail; Ok(head)
    }
    fn byte(&mut self) -> Result<u8> { self.take(1)?.first().copied().ok_or(DECODE) }
    fn vector(&mut self) -> Result<&'a [u8]> {
        let size = self.take(2)?;
        let count = usize::from(u16::from_be_bytes([size[0], size[1]]));
        self.take(count)
    }
}
fn u24(bytes: &[u8]) -> usize { (usize::from(bytes[0]) << 16) | (usize::from(bytes[1]) << 8) | usize::from(bytes[2]) }
fn put24(bytes: &mut Vec<u8>, value: usize) -> Result<()> {
    if value > 0xff_ffff { return Err(INTERNAL); }
    bytes.extend_from_slice(&[(value >> 16) as u8, (value >> 8) as u8, value as u8]); Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
