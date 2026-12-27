//! The message by which an operator gives a phone the settings for its data connection: an
//! access point, and a start page for the browser. Without them the phone does not even try.
//! It asks its user before it saves them.
//!
//! The document is OMA "Provisioning Content" 1.1 in WAP Binary XML. It travels as a WAP push
//! in text messages (3GPP TS 23.040), and these on the phone's own channel (TS 24.011).

use std::collections::VecDeque;

use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;

/// Protocol of text messages.
pub(crate) const SMS: u8 = 9;
/// Octets of the document that fit in a text message, behind the header of 12.
const PART: usize = 128;

/// An element with a type: the token of the type, then what is in it.
fn characteristic(kind: &[u8], content: &[Vec<u8>]) -> Vec<u8> {
    [&[0xC6], kind, &[1], &content.concat(), &[1]].concat()
}

/// A parameter: the token of its name, and its value as a text.
fn text(name: &[u8], value: &str) -> Vec<u8> {
    [&[0x87], name, &[0x06, 0x03], value.as_bytes(), &[0, 1]].concat()
}

/// The same with a token as the value.
fn token(name: u8, value: u8) -> Vec<u8> {
    vec![0x87, name, 0x06, value, 1]
}

/// The settings, with a name that the phone shows and the address of the start page.
fn document(name: &str, page: &str) -> Vec<u8> {
    // "0, 1" turns to the second page of tokens, which is for applications, and "0, 0" back
    [
        // version 1.3, "PROV 1.0", UTF-8, no table of strings; the root
        vec![0x03, 0x0B, 0x6A, 0, 0x45],
        // BOOTSTRAP: NAME
        characteristic(&[0x56], &[text(&[0x07], name)]),
        // NAPDEF: NAPID, BEARER = GSM-GPRS, NAME, NAP-ADDRESS, NAP-ADDRTYPE = APN, and INTERNET:
        // without that, Java programs do not take it
        characteristic(&[0x55], &[
            text(&[0x11], "nemu"),
            token(0x10, 0xAB),
            text(&[0x07], name),
            text(&[0x08], "internet"),
            token(0x09, 0x89),
            vec![0x87, 0x14, 1],
        ]),
        // APPLICATION: APPID = browsing, NAME, TO-NAPID; RESOURCE: URI, STARTPAGE
        characteristic(&[0, 1, 0x55], &[
            text(&[0x36, 0, 0], "w2"),
            text(&[0x07], name),
            text(&[0x22], "nemu"),
            characteristic(&[0, 1, 0x59], &[text(&[0x3A, 0, 0], page), vec![0x87, 0x1C, 1]]),
        ]),
        vec![1],
    ]
    .concat()
}

/// The text messages with the settings, in order, each as what the layer below carries.
///
/// `identity` is the number of the phone's card (IMSI). It proves to the phone that the message
/// is from its operator, or the phone drops it without a sign.
pub(crate) fn settings(name: &str, page: &str, identity: &[u8]) -> VecDeque<Vec<u8>> {
    let document = document(name, page);
    let mut proof = Hmac::<Sha1>::new_from_slice(identity).expect("any length is a key");
    proof.update(&document);
    let proof: String = proof.finalize().into_bytes().iter().map(|octet| format!("{octet:02X}")).collect();
    // A push; the length of its headers; its content type with a length of its own:
    // "application/vnd.wap.connectivity-wbxml", SEC = NETWPIN, MAC
    let push = [&[1, 0x06, 47, 0x1F, 45, 0xB6, 0x91, 0x80, 0x92], proof.as_bytes(), &[0], &document].concat();
    let parts = push.chunks(PART);
    let count = parts.len() as u8;
    let parts = parts.zip(1..).map(|(part, number)| {
        // to the port for pushes; part of a longer message
        let header = [11, 5, 4, 0x0B, 0x84, 0xC0, 0x02, 0, 3, 1, count, number];
        // SMS-DELIVER with such a header, and whether more follow; from "Nemu", 8-bit data; the
        // time does not matter
        let from = [0x40 | u8::from(number == count) << 2, 7, 0xD0, 0xCE, 0x72, 0xBB, 0x0E];
        let length = (header.len() + part.len()) as u8;
        let message = [&from[..], &[0, 0x04, 0x62, 0x10, 0x10, 0, 0, 0, 0, length], &header, part].concat();
        // from a message centre with a made-up number, to the phone
        let relay = [&[1, number, 4, 0x91, 0x21, 0x43, 0x65, 0, message.len() as u8], &message[..]].concat();
        [&[SMS, 0x01, relay.len() as u8], &relay[..]].concat()
    });
    parts.collect()
}
