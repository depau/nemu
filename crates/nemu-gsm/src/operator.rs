//! The message by which an operator gives a phone the settings for its data connection: an
//! access point, and a start page for the browser. Without them the phone does not even try.
//! It asks its user before it saves them.
//!
//! The document is OMA "Provisioning Content" 1.1 in WAP Binary XML. It travels as a WAP push
//! in text messages, see [`crate::text`].
//!
//! Phones before OMA's document, like the Nokia 3410, take instead the "browser settings" of
//! Nokia and Ericsson's "Over The Air Settings Specification" 7.0: a WAP push to the port of
//! their own programs, with a WBXML document of CHARACTERISTICs. [`browser`] makes that one.

use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;

use crate::text::Text;

/// Octets of the document that fit in a text message, behind the header of 12.
const PART: usize = 128;

/// The port of the phone's settings program, and where a phone sends its own from.
const OTA: u16 = 49999;
const ANSWERS: u16 = 0xC002;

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
        // APPLICATION: MMS, using the same local GPRS access point. No internet is needed.
        characteristic(&[0, 1, 0x55], &[
            text(&[0x36, 0, 0], "w4"),
            text(&[0x07], name),
            text(&[0x22], "nemu"),
            text(&[0, 1, 0x34, 0, 0], crate::mms::ADDRESS),
        ]),
        vec![1],
    ]
    .concat()
}

/// The text messages with the settings, in order, as the phone gets them.
///
/// `identity` is the number of the phone's card (IMSI). It proves to the phone that the message
/// is from its operator, or the phone drops it without a sign.
pub(crate) fn settings(name: &str, page: &str, identity: &[u8]) -> Vec<Vec<u8>> {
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
        let data = [&header, part].concat();
        // 8-bit data; the time does not matter
        Text { coding: 4, header: true, length: data.len() as u8, data, ..Text::default() }.deliver(name, (0, 0))
    });
    parts.collect()
}

/// A parameter of the "browser settings" document: the token of its name, and its value as
/// another token.
fn ota_token(name: u8, value: u8) -> Vec<u8> {
    vec![0x87, name, value, 0x01]
}

/// The same with its value as a string of its own.
fn ota_text(name: u8, value: &str) -> Vec<u8> {
    [&[0x87, name, 0x11, 0x03], value.as_bytes(), &[0, 0x01]].concat()
}

/// Who the message is from, and whom the phone calls for the internet. Every phone displays digits.
const NUMBER: &str = "6368";

/// The "browser settings" message of the OTA settings specification 7.0, for a connection by a
/// phone call: where to call, what kind of call, and the gateway of the browser, as one text
/// message. The phone asks its user before it saves them, as with [`settings`].
pub(crate) fn browser(page: &str) -> Vec<u8> {
    // A CHARACTERISTIC of the kind ADDRESS holds how to reach the gateway: over GSM's own
    // data calls, at the number [`NUMBER`], a modem's call at 9600 bits a second, which the
    // network answers with PAP and no name of its own.
    let address = [
        ota_token(0x12, 0x45), // BEARER = GSM/CSD
        ota_text(0x13, "10.0.0.1"), // PROXY, the gateway
        ota_token(0x14, 0x61), // PORT = 9201, connection-oriented
        ota_text(0x21, NUMBER), // CSD_DIALSTRING
        ota_token(0x28, 0x72), // CSD_CALLTYPE = ANALOGUE
        ota_token(0x29, 0x6B), // CSD_CALLSPEED = 9600
        ota_token(0x22, 0x70), // PPP_AUTHTYPE = PAP
    ].concat();
    // WBXML 1.1, no public identifier, UTF-8, no strings of its own: CHARACTERISTIC-LIST
    // with content, an ADDRESS, then the start page and the name, as they are.
    let document = [
        &[0x01, 0x01, 0x6A, 0x00, 0x45][..],
        &[0xC6, 0x06, 0x01], &address, &[0x01],
        &[0x86, 0x07, 0x11, 0x03], page.as_bytes(), &[0, 0x01],
        &[0xC6, 0x08, 0x01], &ota_text(0x15, "Nemu"), &[0x01],
        &[0x01],
    ].concat();
    // A WSP push: a number of its own, the type Push, and as headers the type of the document
    // as a value of its own length, then the mark of UTF-8. The length of the value has its
    // own sign, 0x1F, as it is longer than the thirty that fit in a plain octet.
    let content = b"application/x-wap-prov.browser-settings\0";
    let typed = [&[0x1F, content.len() as u8 + 2][..], content, &[0x81, 0xEA]].concat();
    let push = [&[0x01, 0x06][..], &[typed.len() as u8], &typed, &document].concat();
    // To the port of the phone's own settings program, as one part of 8-bit data for the
    // phone itself rather than its card.
    let [high, low] = OTA.to_be_bytes();
    let [answers, own] = ANSWERS.to_be_bytes();
    let header = [6, 5, 4, high, low, answers, own];
    let data = [&header[..], &push].concat();
    Text { protocol: 0, coding: 0xF5, header: true, length: data.len() as u8, data, ..Text::default() }
        .deliver(NUMBER, (1_798_461_240, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tokens of a document: each element says whether attributes and content follow, and each of these
    /// has its end. The 3410 drops a message without a word if that is not so.
    fn element(document: &mut &[u8], values: &mut Vec<String>) {
        let next = |document: &mut &[u8]| {
            let (&token, rest) = document.split_first().expect("no end");
            *document = rest;
            token
        };
        let tag = next(document);
        assert!((5..=7).contains(&(tag & 0x3F)), "{tag:#X}");
        if tag & 0x80 != 0 {
            loop {
                match next(document) {
                    1 => break,
                    3 => {
                        let end = document.iter().position(|&b| b == 0).expect("no end");
                        values.push(String::from_utf8(document[..end].to_vec()).unwrap());
                        *document = &document[end + 1..];
                    }
                    _ => {}
                }
            }
        }
        while tag & 0x40 != 0 && document[0] != 1 {
            element(document, values);
        }
        if tag & 0x40 != 0 {
            next(document);
        }
    }

    #[test]
    fn the_browser_settings_are_one_text_with_a_whole_document() {
        let text = browser("http://nemu/");
        let at = text.windows(4).position(|w| w == [1, 1, 0x6A, 0]).unwrap();
        let header = text.windows(7).position(|w| w[..5] == [6, 5, 4, 0xC3, 0x4F]).unwrap();
        assert!(text.len() - header <= 140, "{}", text.len() - header);
        let (mut document, mut values) = (&text[at + 4..], vec![]);
        element(&mut document, &mut values);
        assert!(document.is_empty(), "{document:X?}");
        assert_eq!(values, ["10.0.0.1", "6368", "http://nemu/", "Nemu"]);
    }
}
