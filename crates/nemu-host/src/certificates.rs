//! A private RSA authority belonging to one emulated phone, never to an export or snapshot.
#![forbid(unsafe_code)]
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
#[cfg(test)]
use std::time::Duration;
use rsa::{PrivateKey, pkcs1::EncodeRsaPublicKey, pkcs8::{DecodePrivateKey, EncodePrivateKey, EncodePublicKey}, traits::PublicKeyParts};
use sha1::{Digest, Sha1};
use yasna::{DERWriter, Tag, models::ObjectIdentifier};
use zeroize::Zeroizing;

pub(crate) const KEY_FILE: &str = "tls-root.pk8";
/// How many leaves are kept, so that a page with many names stays bounded.
const LEAVES: usize = 64;
pub(crate) const NAME: &str = "Nemu Internet";
const SIGNATURE: &[u8] = &[0x30, 0x0d, 6, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 5, 5, 0];
const PURPOSES: &[u8] = &[6, 8, 0x2b, 6, 1, 5, 5, 7, 3, 1, 6, 10, 0x2b, 6, 1, 4, 1, 0x5e, 1, 0x31, 4, 1, 6, 10, 0x2b, 6, 1, 4, 1, 0x5e, 1, 0x31, 4, 2];

fn invalid() -> io::Error { io::Error::new(io::ErrorKind::InvalidData, "the phone's secure-pages key is damaged") }
fn crypto<E: std::error::Error + Send + Sync + 'static>(error: E) -> io::Error { io::Error::other(error) }

struct Random;
impl rand_core::TryRng for Random {
    type Error = getrandom::Error;
    fn try_next_u32(&mut self) -> Result<u32, Self::Error> { let mut bytes = [0; 4]; getrandom::fill(&mut bytes)?; Ok(u32::from_le_bytes(bytes)) }
    fn try_next_u64(&mut self) -> Result<u64, Self::Error> { let mut bytes = [0; 8]; getrandom::fill(&mut bytes)?; Ok(u64::from_le_bytes(bytes)) }
    fn try_fill_bytes(&mut self, bytes: &mut [u8]) -> Result<(), Self::Error> { getrandom::fill(bytes) }
}
impl rand_core::TryCryptoRng for Random {}

fn generate() -> io::Result<PrivateKey> { PrivateKey::new(&mut Random, 2048).map_err(crypto) }

/// The key that is already there, or `None` while it is still being made.
#[cfg(test)]
pub(crate) static SLOW: AtomicBool = AtomicBool::new(false);

pub(crate) struct Authority {
    root: PrivateKey,
    certificate: Arc<[u8]>,
    subject: Vec<u8>,
    /// Leaves that have already been made, by the name they are for.
    leaves: Mutex<HashMap<String, Leaf>>,
}

/// A leaf key and its certificate, for one name.
struct Leaf {
    key: Arc<PrivateKey>,
    certificate: Arc<[u8]>,
}

impl Authority {
    /// The key that is already there, or `None` while it is still being made.
    pub(crate) fn load(folder: &Path) -> io::Result<Option<Self>> {
        let path = folder.join(KEY_FILE);
        let mut bytes = Zeroizing::new(Vec::new());
        let root = match File::open(&path) {
            Ok(file) => {
                file.take(4097).read_to_end(&mut bytes)?;
                if bytes.len() > 4096 { return Err(invalid()); }
                let key = PrivateKey::from_pkcs8_der(&bytes).map_err(|_| invalid())?;
                if key.n().bits_vartime() != 2048 { return Err(invalid()); }
                key
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let subject = distinguished(NAME);
        let certificate = certificate(&root, &root, &subject, &subject, None)?.into();
        Ok(Some(Self { root, certificate, subject, leaves: Mutex::new(HashMap::new()) }))
    }

    /// Make the key on a thread of its own, at the lowest priority. Nothing is said when it fails:
    /// the next start simply goes on without the root.
    pub(crate) fn spawn(folder: PathBuf) {
        if folder.join(KEY_FILE).exists() { return; }
        let _ = thread::Builder::new().name("nemu-key".into()).spawn(move || {
            crate::system::low_priority();
            let _ = make(&folder);
        });
    }

    pub fn certificate(&self) -> Arc<[u8]> { self.certificate.clone() }

    pub fn leaf(&self, name: &str) -> io::Result<(Arc<PrivateKey>, Arc<[u8]>)> {
        let name = match url::Host::parse(name).map_err(crypto)? {
            url::Host::Domain(name) => name,
            url::Host::Ipv4(ip) => ip.to_string(),
            url::Host::Ipv6(ip) => ip.to_string(),
        };
        let mut leaves = self.leaves.lock().unwrap();
        if let Some(leaf) = leaves.get(&name) {
            return Ok((leaf.key.clone(), leaf.certificate.clone()));
        }
        if leaves.len() == LEAVES {
            if let Some(oldest) = leaves.keys().next().cloned() { leaves.remove(&oldest); }
        }
        let common = if name.len() <= 64 { name.as_str() } else { "Nemu secure page" };
        let subject = distinguished(common);
        let leaf = generate()?;
        let certificate = certificate(&leaf, &self.root, &subject, &self.subject, Some(&name))?;
        let leaf = Leaf { key: Arc::new(leaf), certificate: certificate.into() };
        let answer = (leaf.key.clone(), leaf.certificate.clone());
        leaves.insert(name, leaf);
        Ok(answer)
    }

    /// [H] The same public fields and trust purposes as a native X.509 CA import.
    pub fn record(&self) -> io::Result<Vec<u8>> {
        let public = self.root.to_public_key().to_pkcs1_der().map_err(crypto)?;
        let mut bytes = vec![0; 4];
        bytes.extend_from_slice(&[1, 0x43, 2, 0x10, 20, 0, 20, 20]);
        bytes.extend_from_slice(&Sha1::digest(&self.certificate));
        bytes.extend_from_slice(&Sha1::digest(public.as_bytes()));
        bytes.extend_from_slice(&[0; 20]); // The self-signed root deliberately has no authorityKeyIdentifier.
        bytes.extend_from_slice(&Sha1::digest(&self.subject));
        bytes.extend_from_slice(&Sha1::digest(&self.subject));
        bytes.push((NAME.len() + 1) as u8);
        bytes.extend_from_slice(NAME.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&(PURPOSES.len() as u16).to_be_bytes());
        bytes.extend_from_slice(PURPOSES);
        bytes.extend_from_slice(&[0; 4]);
        bytes.resize(bytes.len().next_multiple_of(8), 0);
        let length = bytes.len() as u32;
        bytes[..4].copy_from_slice(&length.to_le_bytes());
        Ok(bytes)
    }
}

/// Write the key to a file of its own, whole or not at all. A file that is already there wins.
pub(crate) fn make(folder: &Path) -> io::Result<()> {
    let path = folder.join(KEY_FILE);
    if path.exists() { return Ok(()); }
    #[cfg(test)]
    if SLOW.load(Ordering::Relaxed) { thread::sleep(Duration::from_secs(1)); }
    let key = generate()?;
    let bytes = key.to_pkcs8_der().map_err(crypto)?;
    let mut random = [0; 8];
    getrandom::fill(&mut random).map_err(crypto)?;
    let part = folder.join(format!(
        "{KEY_FILE}.{}.part",
        random.iter().map(|byte| format!("{byte:02x}")).collect::<String>()
    ));
    let mut options = File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&part)?;
    file.write_all(bytes.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&part, &path)?;
    crate::storage::sync_folder(folder)?;
    Ok(())
}

fn distinguished(name: &str) -> Vec<u8> {
    yasna::construct_der(|w| w.write_sequence(|w| w.next().write_set(|w| w.next().write_sequence(|w| {
        w.next().write_oid(&ObjectIdentifier::from_slice(&[2, 5, 4, 3]));
        w.next().write_utf8_string(name);
    }))))
}

fn extension(writer: DERWriter<'_>, oid: &[u64], critical: bool, value: &[u8]) {
    writer.write_sequence(|w| {
        w.next().write_oid(&ObjectIdentifier::from_slice(oid));
        if critical { w.next().write_bool(true); }
        w.next().write_bytes(value);
    });
}

fn certificate(key: &PrivateKey, signer: &PrivateKey, subject: &[u8], issuer: &[u8], name: Option<&str>) -> io::Result<Vec<u8>> {
    let spki = key.to_public_key().to_public_key_der().map_err(crypto)?;
    let public = key.to_public_key().to_pkcs1_der().map_err(crypto)?;
    let key_id = Sha1::digest(public.as_bytes());
    let mut serial = [0; 16];
    if name.is_some() { getrandom::fill(&mut serial).map_err(crypto)?; serial[0] = (serial[0] & 0x7f) | 1; }
    let tbs = yasna::construct_der(|w| w.write_sequence(|w| {
        w.next().write_tagged(Tag::context(0), |w| w.write_u8(2));
        if name.is_some() { w.next().write_bigint_bytes(&serial, true); } else { w.next().write_u8(1); }
        w.next().write_der(SIGNATURE);
        w.next().write_der(issuer);
        w.next().write_sequence(|w| {
            // Use UTCTime within signed 32-bit Unix time, including the phone's unset-date era.
            // Modern upstream validity is checked separately against the real host clock.
            w.next().write_der(b"\x17\x0d000101000000Z");
            w.next().write_der(b"\x17\x0d371231235959Z");
        });
        w.next().write_der(subject);
        w.next().write_der(spki.as_bytes());
        w.next().write_tagged(Tag::context(3), |w| w.write_sequence(|w| {
            let constraints = yasna::construct_der(|w| w.write_sequence(|w| {
                if name.is_none() { w.next().write_bool(true); w.next().write_u8(0); }
            }));
            extension(w.next(), &[2, 5, 29, 19], true, &constraints);
            let usage = yasna::construct_der(|w| {
                if name.is_none() { w.write_bitvec_bytes(&[6], 7); } else { w.write_bitvec_bytes(&[0xa0], 3); }
            });
            extension(w.next(), &[2, 5, 29, 15], true, &usage);
            let ski = yasna::construct_der(|w| w.write_bytes(&key_id));
            extension(w.next(), &[2, 5, 29, 14], false, &ski);
            if let Some(name) = name {
                let san = yasna::construct_der(|w| w.write_sequence(|w| {
                    match name.parse::<IpAddr>() {
                        Ok(IpAddr::V4(ip)) => w.next().write_tagged_implicit(Tag::context(7), |w| w.write_bytes(&ip.octets())),
                        Ok(IpAddr::V6(ip)) => w.next().write_tagged_implicit(Tag::context(7), |w| w.write_bytes(&ip.octets())),
                        Err(_) => w.next().write_tagged_implicit(Tag::context(2), |w| w.write_ia5_string(name)),
                    }
                }));
                extension(w.next(), &[2, 5, 29, 17], false, &san);
                let eku = yasna::construct_der(|w| w.write_sequence(|w| w.next().write_oid(&ObjectIdentifier::from_slice(&[1, 3, 6, 1, 5, 5, 7, 3, 1]))));
                extension(w.next(), &[2, 5, 29, 37], false, &eku);
            }
        }));
    }));
    let signature = signer.pkcs1v15_sign::<Sha1>(&tbs).map_err(crypto)?;
    Ok(yasna::construct_der(|w| w.write_sequence(|w| {
        w.next().write_der(&tbs);
        w.next().write_der(SIGNATURE);
        w.next().write_bitvec_bytes(&signature, signature.len() * 8);
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn folder(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("nemu-certificates-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn the_key_file_is_private_and_is_reused() {
        let folder = folder("private");
        make(&folder).unwrap();
        let authority = Authority::load(&folder).unwrap().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(folder.join(KEY_FILE)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "the key file is private");
        }
        let again = Authority::load(&folder).unwrap().unwrap();
        assert_eq!(again.certificate(), authority.certificate(), "the same key is used again");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_damaged_key_file_is_refused_not_panicked_on() {
        let folder = folder("damaged");
        std::fs::write(folder.join(KEY_FILE), b"not a key").unwrap();
        assert!(Authority::load(&folder).is_err());
        assert_eq!(std::fs::read(folder.join(KEY_FILE)).unwrap(), b"not a key", "the damaged file is left alone");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn an_oversized_key_file_is_refused() {
        let folder = folder("oversized");
        std::fs::write(folder.join(KEY_FILE), vec![0; 4097]).unwrap();
        assert!(Authority::load(&folder).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
