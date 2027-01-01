use super::*;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::LazyLock;
use std::thread;
use std::time::{Duration, Instant};
use rsa::{Generate, pkcs8::{DecodePrivateKey, EncodePrivateKey}};

fn identity() -> (Arc<PrivateKey>, Arc<[u8]>) {
    static PAIR: LazyLock<(Arc<PrivateKey>, Arc<[u8]>)> = LazyLock::new(|| {
        let key = PrivateKey::try_generate().unwrap();
        let der = key.to_pkcs8_der().unwrap();
        let pair = rcgen::KeyPair::try_from(&rustls::pki_types::PrivatePkcs8KeyDer::from(der.as_bytes())).unwrap();
        let cert = rcgen::CertificateParams::new(vec!["test.nemu".into()]).unwrap().self_signed(&pair).unwrap();
        (Arc::new(key), Arc::from(cert.der().as_ref()))
    });
    PAIR.clone()
}

fn hello() -> Vec<u8> {
    let mut body = vec![3, 1];
    body.extend_from_slice(&[7; 32]);
    body.extend_from_slice(&[0, 0, 2, 0, 0x2f, 1, 0]);
    let mut message = vec![1];
    put24(&mut message, body.len()).unwrap();
    message.extend_from_slice(&body);
    let mut record = vec![22, 3, 1];
    record.extend_from_slice(&(message.len() as u16).to_be_bytes());
    record.extend_from_slice(&message);
    record
}

fn hex(text: &str) -> Vec<u8> {
    text.as_bytes().chunks_exact(2).map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap()).collect()
}

fn record(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut record = vec![kind, 3, 1];
    record.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    record.extend_from_slice(payload);
    record
}

fn client_parts(server_random: u8, first: &[u8], later: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let (key, cert) = identity();
    let mut server = Connection::new(key.clone(), cert).unwrap();
    server.randoms[32..].fill(server_random);
    let hello = hello();
    assert_eq!(server.feed(&hello).unwrap(), hello.len());
    let sent = server.outgoing().len();
    server.sent(sent);
    let mut premaster = vec![3, 1];
    premaster.extend_from_slice(&[7; 46]);
    let ciphertext = key.to_public_key().pkcs1v15_encrypt(&premaster).unwrap();
    let mut body = Vec::new();
    body.extend_from_slice(&(ciphertext.len() as u16).to_be_bytes());
    body.extend_from_slice(&ciphertext);
    let mut exchange = vec![16];
    put24(&mut exchange, body.len()).unwrap();
    exchange.extend_from_slice(&body);
    let exchange = record(22, &exchange);
    assert_eq!(server.feed(&exchange).unwrap(), exchange.len());
    let finished = server.finished(b"client finished").unwrap();
    let mut message = vec![20];
    put24(&mut message, finished.len()).unwrap();
    message.extend_from_slice(&finished);
    let read = server.read.as_ref().unwrap();
    let mut cipher = Cipher { mac: read.mac, key: read.key, iv: read.iv, sequence: read.sequence };
    let mut flight = hello;
    flight.extend_from_slice(&exchange);
    flight.extend_from_slice(&[20, 3, 1, 0, 1, 1]);
    cipher.seal(22, &mut message).unwrap();
    flight.extend_from_slice(&record(22, &message));
    if !first.is_empty() {
        let mut data = first.to_vec();
        cipher.seal(23, &mut data).unwrap();
        flight.extend_from_slice(&record(23, &data));
    }
    let mut rest = Vec::new();
    if !later.is_empty() {
        let mut data = later.to_vec();
        cipher.seal(23, &mut data).unwrap();
        rest.extend_from_slice(&record(23, &data));
    }
    (flight, rest)
}

fn client_flight(server_random: u8, plain: &[u8]) -> Vec<u8> {
    client_parts(server_random, plain, &[]).0
}

fn sealed_records(payloads: &[&[u8]]) -> Vec<u8> {
    let mut cipher = Cipher { mac: [0x33; 20], key: [0x22; 16], iv: [0x44; 16], sequence: 0 };
    let mut wire = vec![];
    for payload in payloads {
        let mut data = payload.to_vec();
        cipher.seal(23, &mut data).unwrap();
        wire.extend_from_slice(&[23, 3, 1]);
        wire.extend_from_slice(&(data.len() as u16).to_be_bytes());
        wire.extend_from_slice(&data);
    }
    wire
}

#[test]
fn handshake_takes_the_whole_client_flight_and_its_plaintext_in_one_chunk() {
    let (key, cert) = identity();
    let mut server = Connection::new(key, cert).unwrap();
    server.randoms[32..].fill(11);
    let flight = client_flight(11, b"GET / HTTP/1.0\r\n\r\n");
    let (to_worker, from_worker) = std::sync::mpsc::sync_channel(4);
    let (to_phone, _from_phone) = std::sync::mpsc::sync_channel(100);
    to_worker.send(flight).unwrap();
    let cancel = crate::https::Cancel::default();
    let (plain, leftover) = crate::internet::handshake(&mut server, &from_worker, &to_phone, &cancel).unwrap();
    assert_eq!(plain, b"GET / HTTP/1.0\r\n\r\n");
    assert!(leftover.is_empty());
    assert!(server.is_open());
}

#[test]
fn a_quiet_secure_connection_ends_after_the_silence_limit() {
    let (key, cert) = identity();
    let mut phone = receiving(key, cert);
    let (to_worker, from_worker) = std::sync::mpsc::sync_channel(4);
    let (to_phone, _from_phone) = std::sync::mpsc::sync_channel(4);
    struct Quiet;
    impl Read for Quiet {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, "quiet"))
        }
    }
    impl Write for Quiet {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> { Ok(bytes.len()) }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }
    let mut quiet = Quiet;
    let cancel = crate::https::Cancel::default();
    let start = Instant::now();
    crate::internet::relay(&mut phone, &mut quiet, &from_worker, &to_phone, vec![], vec![], &cancel, Duration::from_millis(50)).unwrap();
    assert!(start.elapsed() < Duration::from_secs(2));
    drop(to_worker);
}

#[test]
fn a_failed_site_reads_the_request_before_its_page() {
    let (key, cert) = identity();
    let mut server = Connection::new(key, cert).unwrap();
    server.randoms[32..].fill(11);
    let (flight, later) = client_parts(11, b"", b"GET / HTTP/1.0\r\n\r\n");
    let (to_worker, from_worker) = std::sync::mpsc::sync_channel(8);
    let (to_phone, _from_phone) = std::sync::mpsc::sync_channel(100);
    to_worker.send(flight).unwrap();
    let cancel = crate::https::Cancel::default();
    let (plain, leftover) = crate::internet::handshake(&mut server, &from_worker, &to_phone, &cancel).unwrap();
    assert!(plain.is_empty());
    to_worker.send(later).unwrap();
    let discarded = crate::internet::discard_request(&mut server, &from_worker, &to_phone, leftover, plain, &cancel).unwrap();
    assert_eq!(discarded, b"GET / HTTP/1.0\r\n\r\n");
    assert!(from_worker.try_recv().is_err(), "the request was read");
}

#[test]
fn exchange_takes_every_record_in_a_chunk_and_one_byte_at_a_time() {
    let (key, cert) = identity();
    let wire = sealed_records(&[b"GET /one HTTP/1.0\r\n\r\n", b"GET /two HTTP/1.0\r\n\r\n"]);
    for whole in [true, false] {
        let mut connection = receiving(key.clone(), cert.clone());
        let (to_phone, _from_phone) = std::sync::mpsc::sync_channel(4);
        let mut plain = vec![];
        let mut read = |bytes: &[u8]| { plain.extend_from_slice(bytes); true };
        if whole {
            assert_eq!(crate::internet::exchange(&mut connection, &wire, &to_phone, &mut read).unwrap(), wire.len());
        } else {
            for byte in &wire {
                assert_eq!(crate::internet::exchange(&mut connection, &[*byte], &to_phone, &mut read).unwrap(), 1);
            }
        }
        assert_eq!(plain, b"GET /one HTTP/1.0\r\n\r\nGET /two HTTP/1.0\r\n\r\n");
    }
}

fn sending(key: Arc<PrivateKey>, cert: Arc<[u8]>) -> Connection {
    let mut connection = Connection::new(key, cert).unwrap();
    connection.phase = Phase::Open;
    connection.writing = true;
    connection.write = Some(Cipher { mac: [0x55; 20], key: [0x66; 16], iv: [0x77; 16], sequence: 0 });
    connection
}

#[test]
fn send_all_seals_more_than_one_record() {
    let (key, cert) = identity();
    let mut connection = sending(key, cert);
    let (to_phone, from_phone) = std::sync::mpsc::sync_channel(8);
    let data = vec![b'x'; 40_000];
    assert_eq!(crate::internet::send_all(&mut connection, &data, &to_phone).unwrap(), data.len());
    let mut wire = vec![];
    while let Ok(chunk) = from_phone.try_recv() { wire.extend_from_slice(&chunk); }
    assert!(wire.len() > 16 * 1024);
    assert!(connection.outgoing().is_empty());
}

#[test]
fn send_all_does_not_wait_when_the_phone_is_not_reading() {
    let (key, cert) = identity();
    let mut connection = sending(key, cert);
    let (to_phone, _from_phone) = std::sync::mpsc::sync_channel(1);
    to_phone.try_send(vec![9]).unwrap();
    let start = Instant::now();
    assert_eq!(crate::internet::send_all(&mut connection, &[b'x'; 100], &to_phone).unwrap(), 100);
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(!connection.outgoing().is_empty());
}

#[test]
fn prf_matches_independent_openssl_vectors_including_overlapping_secret_halves() {
    // OpenSSL TLS1-PRF with digest MD5-SHA1. The first is also the customary PRF Testvector.
    let mut output = [0; 104];
    prf(&[0xab; 48], b"PRF Testvector", &[0xcd; 64], &mut output).unwrap();
    assert_eq!(output.as_slice(), hex("d3d4d1e349b5d515044666d51de32bab258cb521b6b053463e354832fd976754443bcf9a296519bc289abcbc1187e4ebd31e602353776c408aafb74cbc85eff69255f9788faa184cbb957a9819d84a5d7eb006eb459d3ae8de9810454b8b2d8f1afbc655a8c9a013"));
    let mut odd = [0; 37];
    prf(&[1, 2, 3, 4, 5], b"test", &[6, 7, 8, 9], &mut odd).unwrap();
    assert_eq!(odd.as_slice(), hex("086f2669388394f842192b333d55076791503f9e12ed7b5642b5295644e37c9fb8843a5ff7"));
}

#[test]
fn fragmented_handshake_and_transport_produce_the_same_server_flight() {
    let (key, cert) = identity();
    let input = hello();
    for cut in 1..input.len() - 5 {
        let mut connection = Connection::new(key.clone(), cert.clone()).unwrap();
        // Fix only the public server random to compare independent fragmentation layouts.
        connection.randoms[32..].fill(11);
        let mut full = Connection::new(key.clone(), cert.clone()).unwrap();
        full.randoms[32..].fill(11);
        assert_eq!(full.feed(&input).unwrap(), input.len());
        for piece in [&input[5..5 + cut], &input[5 + cut..]] {
            let mut record = vec![22, 3, 1];
            record.extend_from_slice(&(piece.len() as u16).to_be_bytes());
            record.extend_from_slice(piece);
            for byte in record { assert_eq!(connection.feed(&[byte]).unwrap(), 1); }
        }
        assert_eq!(connection.outgoing(), full.outgoing());
        assert!(connection.phase == Phase::Key);
    }
}

#[test]
fn malformed_records_are_bounded_and_do_not_panic() {
    let (key, cert) = identity();
    let seed = hello();
    let mut random = 0x6a09e667u32;
    for case in 0..1024 {
        let mut input = if case < 512 { seed.clone() } else { vec![0; case - 500] };
        for _ in 0..1 + case % 8 {
            random = random.wrapping_mul(1664525).wrapping_add(1013904223);
            let at = random as usize % input.len();
            input[at] ^= (random >> 24) as u8;
        }
        let mut connection = Connection::new(key.clone(), cert.clone()).unwrap();
        for piece in input.chunks(1 + case % 29) {
            let mut used = 0;
            while used < piece.len() {
                match connection.feed(&piece[used..]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => used += n,
                }
                connection.sent(connection.outgoing().len());
                connection.consumed(connection.plaintext().len());
            }
            if connection.is_closed() { break; }
        }
        assert!(connection.record.len() <= ENCRYPTED + 5);
        assert!(connection.handshake.len() <= HANDSHAKE);
        assert!(connection.outgoing().len() <= PLAIN + 1024);
        assert!(connection.plaintext().len() <= PLAIN);
    }
}

fn receiving(key: Arc<PrivateKey>, cert: Arc<[u8]>) -> Connection {
    let mut connection = Connection::new(key, cert).unwrap();
    connection.phase = Phase::Open;
    connection.reading = true;
    connection.read = Some(Cipher { mac: [0x33; 20], key: [0x22; 16], iv: [0x44; 16], sequence: 0 });
    connection
}

#[test]
fn independent_cbc_records_allow_empty_and_one_byte_split_fragments() {
    // MACs: Python hmac/SHA1; CBC: openssl enc -aes-128-cbc -nopad.
    let wire = hex(concat!(
        "17030100201778ffd946cbd3df7df4eab875d5d3ccd5905bf9d879e53d0b4759456f31c665",
        "17030100208cd291bab6a8016a1324a4518b487f4baee32605309227d5ca9c54676395962e",
        "17030100306d54c43ee1ff436357a13d6dd726e5078b2182bdc7ae7b845cd95a76703e97413a48c7c314dfeabe141180a70c9a2561",
    ));
    let (key, cert) = identity();
    let mut connection = receiving(key, cert);
    let mut plain = vec![];
    for byte in wire {
        assert_eq!(connection.feed(&[byte]).unwrap(), 1);
        plain.extend_from_slice(connection.plaintext());
        connection.consumed(connection.plaintext().len());
    }
    assert_eq!(plain, b"Verified TLS record");
}

#[test]
fn a_full_size_authenticated_record_is_delivered_intact() {
    let mut payload = vec![b'A'; PLAIN];
    // Independent Python hmac/SHA1 for sequence 0, type 23, version 0301, length 4000.
    payload.extend_from_slice(&hex("c875b985b4299fb0164d8760c92a27349746ba47"));
    payload.extend_from_slice(&[11; 12]);
    let size = payload.len();
    cbc::Encryptor::<aes::Aes128>::new(&[0x22; 16].into(), &[0x44; 16].into())
        .encrypt_padded::<NoPadding>(&mut payload, size).unwrap();
    let mut record = vec![23, 3, 1];
    record.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    record.extend_from_slice(&payload);
    let (key, cert) = identity();
    let mut connection = receiving(key, cert);
    assert_eq!(connection.feed(&record).unwrap(), record.len());
    assert_eq!(connection.plaintext(), [b'A'; PLAIN]);
}

#[test]
fn corrupted_authenticated_records_never_deliver_plaintext() {
    let original = hex("17030100201778ffd946cbd3df7df4eab875d5d3ccd5905bf9d879e53d0b4759456f31c665");
    let (key, cert) = identity();
    for at in 5..original.len() {
        let mut wire = original.clone();
        wire[at] ^= 0x80;
        let mut connection = receiving(key.clone(), cert.clone());
        assert_eq!(connection.feed(&wire), Err(BAD_MAC));
        assert!(connection.plaintext().is_empty());
        assert!(connection.is_closed());
    }
    for length in [0, 1, 15, 16, 31, 32, PLAIN, ENCRYPTED, ENCRYPTED + 1] {
        let mut wire = vec![23, 3, 1];
        wire.extend_from_slice(&(length as u16).to_be_bytes());
        wire.resize(length + 5, 0);
        let mut connection = receiving(key.clone(), cert.clone());
        assert!(connection.feed(&wire).is_err());
        assert!(connection.plaintext().is_empty());
    }
}

fn flush(connection: &mut Connection, socket: &mut TcpStream) -> std::io::Result<()> {
    socket.write_all(connection.outgoing())?;
    connection.sent(connection.outgoing().len());
    Ok(())
}

/// Test-only network adapter. Production Connection takes bytes and has no socket or listener.
pub(crate) fn fixture_listener() -> (u16, thread::JoinHandle<std::result::Result<(), String>>) {
    let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.private/https"));
    let key = Arc::new(PrivateKey::from_pkcs8_der(&std::fs::read(root.join("server.pk8")).unwrap()).unwrap());
    let cert: Arc<[u8]> = std::fs::read(root.join("server.der")).unwrap().into();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let job = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(90);
        let mut socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                Err(e) => return Err(e.to_string()),
            }
        };
        socket.set_nonblocking(false).map_err(|e| e.to_string())?;
        socket.set_read_timeout(Some(Duration::from_secs(30))).map_err(|e| e.to_string())?;
        socket.set_write_timeout(Some(Duration::from_secs(30))).map_err(|e| e.to_string())?;
        let mut connection = Connection::new(key, cert).map_err(|e| format!("TLS alert {}", e.0))?;
        let mut request = vec![];
        loop {
            let mut wire = [0; 4096];
            let count = socket.read(&mut wire).map_err(|e| e.to_string())?;
            if count == 0 { return Err("peer closed before its HTTP request".into()); }
            let mut used = 0;
            while used < count {
                match connection.feed(&wire[used..count]) {
                    Ok(n) => used += n,
                    Err(e) => { let _ = flush(&mut connection, &mut socket); return Err(format!("TLS alert {}", e.0)); }
                }
                flush(&mut connection, &mut socket).map_err(|e| e.to_string())?;
                request.extend_from_slice(connection.plaintext());
                connection.consumed(connection.plaintext().len());
                if request.len() > PLAIN { return Err("HTTP test request too large".into()); }
                if request.windows(4).any(|p| p == b"\r\n\r\n") {
                    let body = b"<html><body>Verified Rust TLS test.</body></html>";
                    let mut response = format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
                    response.extend_from_slice(body);
                    assert_eq!(connection.send(&response).unwrap(), response.len());
                    connection.close().unwrap();
                    flush(&mut connection, &mut socket).map_err(|e| e.to_string())?;
                    return Ok(());
                }
            }
        }
    });
    (port, job)
}

#[test]
#[ignore = "manual stock OpenSSL interoperability, needs private probe certificate files"]
fn stock_openssl_tls1_client() {
    let (port, job) = fixture_listener();
    let mut child = std::process::Command::new("openssl")
        .args(["s_client", "-connect", &format!("127.0.0.1:{port}"), "-tls1", "-cipher", "AES128-SHA:@SECLEVEL=0", "-quiet", "-verify_return_error", "-verify_hostname", "nemu", "-CAfile"])
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.private/https/root.pem"))
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"GET / HTTP/1.0\r\nHost: nemu\r\n\r\n").unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert!(String::from_utf8_lossy(&result.stdout).contains("Verified Rust TLS test."));
    job.join().unwrap().unwrap();
}
