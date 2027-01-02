//! Buying the preinstalled games of a Series 40 phone, without a server.
//!
//! From about 2007 its games stop after a few plays and ask to be bought. The buying runs
//! over texts: a library on the phone writes to the payment number, and what comes back is
//! for the port that the library listens to. The service that answered closed years ago,
//! and with it the sale, so these games cannot be bought again whatever the phone does:
//! whoever still has one can only play it as it was. Here Nemu answers instead, as the
//! service answered then, and the phone's own dialog says the game is free.
//!
//! The requests differ only in what they buy, so the answers need no table: the port and
//! the registration come out of the request, and what they sit in is always the same.
//!
//! The conversation, from what the phone writes:
//!
//! - `mpg I1;…`: what a purchase costs, and on which port the library listens. The answer
//!   `I1;1-1;<tid>;0;;;;[F;<base64 "Free">;P;;]` gives one way to pay — by text, for
//!   nothing — and no terms address, so the phone keeps its own terms behind its Terms
//!   key.
//! - `mpg C1;…`: the phone's user has accepted that price. The answer
//!   `C1;1-1;<tid>;P;1;;;` confirms one message, and leaves the premium delivery address
//!   out, so the library goes straight to done without paying anyone.
//! - The library then waits for the `S1` that says the purchase went through. Its parser
//!   drops whatever comes while it is not waiting for one, so one comes after the other,
//!   from the confirmation on, until the library takes one.
//! - `mpg N1;…` comes next: the game has asked for its rights, and the `S1` already
//!   granted them. That ends the conversation, and its user hears once that a game was
//!   unlocked. Nothing needs to be answered, but the service heard it, so the phone is
//!   told it went out.
//!
//! The answers say which purchase they are of, as the request does: `<tid>` is the
//! transaction that the library itself put in the request, and the registration of the
//! purchase goes into each `S1`. The middle says `1-1`, the library's version and its
//! revision, as the service's answers did.

use std::path::Path;

use nemu_gsm::text::{Sent, Text};

use super::mail::{files, put, Content, Message, time, BOX, FROM_ONE, WAITING};
use super::Description;

/// Whose games these ask: an SMS service of Nokia's, from the days that the games were
/// sold. Any phone of ours that writes there is buying one of its games.
pub(super) const PURCHASE: &str = "+447717989983";
/// What the answers come from, as the phone shows it. The library takes any sender; this
/// is the shape of the real ones.
pub(super) const SELLER: &str = "0004567";
/// What the answers say where the request said which purchase it is of. The library reads
/// it, and checks it against nothing.
const TID: &str = "nemu";
/// That the phone shows as the price: base64, as the request carries it. "Free".
const FREE: &str = "RnJlZQ==";
/// How often the library waits for the end of the purchase: about one push for every turn
/// of the phone's mail, while its poller keeps asking for two minutes.
const PUSHED: usize = 120;

/// What Nemu did with a game that asked to be bought, for the user to hear once.
#[derive(Debug, PartialEq)]
pub(super) enum Event {
    /// It asked, and was answered: its user has only the phone's own dialog to go by.
    Answered,
    /// Its rights came, so it is playable now.
    Unlocked,
    /// No end of the purchase was heard in time; asking again is all that is left.
    Failed,
}

/// What the library of one phone wrote, and what it needs back.
///
/// One runs from its price question to the moment the game has its rights. `N1` needs no
/// answer, but it ends the conversation and frees this of the pushing.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Games {
    /// The purchase that is going on: where its answers go, what its `S1` says it is of,
    /// and how many pushes of the end are left, by the turns of this phone's mail. It
    /// waits while the library catches up, and is over when the last push came back.
    buying: Option<Buying>,
    /// What the phone's user should hear once, of its game that asked to be bought.
    event: Option<Event>,
}

/// One purchase, between the price question and the rights of the game.
#[derive(Debug, PartialEq)]
struct Buying {
    /// The port that the price question named: everything of the purchase goes to it.
    port: u16,
    /// What the registration of the price question said, without which the library takes
    /// no `S1`. The phone made it when it began asking.
    reg: String,
    /// The price was accepted, so the end of the purchase is on its way, and its pushes
    /// are counted.
    sold: bool,
    /// How many pushes of the end are left.
    pushed: usize,
}

impl Games {
    /// A text of the phone's, to the payment number. What it wrote, and whether the
    /// answer is on its way for the phone to find in its inbox:
    ///
    /// - `Some(true)`: the phone asked something that was answered; it has the answer.
    /// - `Some(false)`: it asked, but its inbox could not take the answer.
    /// - `None`: it did not ask for a purchase (`N1` included, which only ends one).
    ///
    /// Each answer is one short message, so it is put whole, in the order that a service
    /// would have sent them.
    pub(super) fn asks(&mut self, sent: &Sent, dir: &Path) -> Option<bool> {
        if sent.to != PURCHASE {
            return None;
        }
        // The library asks in letters of 7 bits, and the fields sit in their text.
        let what = sent.text.read()?;
        let fields: Vec<&str> = what.split(';').collect();
        let ask = fields.first()?.strip_prefix("mpg ")?;
        let answers: Vec<String> = match ask {
            "I1" => self.begin(&fields[1..]),
            "C1" => self.sold(),
            // The rights question: the `S1` already granted them. Nothing needs to be
            // answered, this purchase is over, and the service heard it.
            "N1" => return self.finished(),
            _ => return None,
        };
        let port = self.buying.as_ref()?.port;
        let mut done = true;
        for answer in answers {
            let parts = Text::answer_port(port, answer.as_bytes(), 0)?;
            for part in parts {
                done &= put_answer(dir, part);
            }
        }
        Some(done)
    }

    /// One more push of the end of the purchase, if it still needs one: the price is
    /// accepted, and the phone has not asked for its rights yet. It waits while anything
    /// else does for the phone, so its end is on its own in front of the library.
    pub(super) fn pushes(&mut self, dir: &Path) -> bool {
        let Some(buying) = &mut self.buying else { return false };
        if buying.pushed == 0 {
            if !buying.sold {
                return false; // its user may still take the phone's own offer
            }
            // The library does not want it any more; another purchase may still.
            self.buying = None;
            self.event.get_or_insert(Event::Failed);
            return false;
        }
        if !files(&dir.join(BOX)).is_empty() {
            return false; // whatever sits there is dropped by the library without a trace
        }
        // A poller of the library asks for this every few seconds for two minutes; each
        // push is for its next ask, and those that come too early are dropped by the
        // library without a trace.
        let push = format!("S1;{TID};0;;{};", buying.reg);
        if !Text::answer_port(buying.port, push.as_bytes(), 0).is_some_and(|parts| parts.into_iter().all(|part| put_answer(dir, part))) {
            return false;
        }
        buying.pushed -= 1;
        true
    }

    /// The purchase ended: the game has its rights. Its user should hear of that once, and
    /// the phone is told the question went out, as the service heard it.
    fn finished(&mut self) -> Option<bool> {
        self.buying = None;
        self.event = Some(Event::Unlocked);
        Some(true)
    }

    /// What the user of the phone should hear once, of the game that asked. It is asked
    /// after every turn of the phone, and said only once.
    pub(super) fn take_event(&mut self) -> Option<Event> {
        self.event.take()
    }

    /// The answer to the price question, as the service gave it, with what the pushes
    /// need to follow it with.
    fn begin(&mut self, fields: &[&str]) -> Vec<String> {
        let port = fields.get(9).and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT);
        let reg = fields.get(6).copied().filter(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit())).unwrap_or("");
        // One purchase at a time: a new question from another game replaces the one that
        // never finished, however far its pushes went. Its user is told of a new purchase
        // only: the poller of the library asks one question many times over.
        let fresh = self.buying.is_none();
        self.buying = Some(Buying { port, reg: reg.into(), sold: false, pushed: 0 }); // none before the price is accepted
        if fresh {
            self.event.get_or_insert(Event::Answered);
        }
        vec![format!("I1;1-1;{TID};0;;;;[F;{FREE};P;;]")]
    }

    /// The answer to the confirmation of the price. From now on the library waits for the
    /// end of the purchase, and [`Games::pushes`] has one for it.
    fn sold(&mut self) -> Vec<String> {
        let Some(buying) = &mut self.buying else { return vec![] };
        (buying.sold, buying.pushed) = (true, PUSHED);
        vec![format!("C1;1-1;{TID};P;1;;;")]
    }

}

/// Does this phone's mail answer the games that ask to be bought? It does, unless its user
/// has turned that off. Phones from before the setting did.
pub(super) fn unlocks(d: &Description) -> bool {
    d.get("answer_games").and_then(|v| v.as_bool()).unwrap_or(true)
}

/// The port that the requests spoke of in every recording: it is in every price question,
/// and read out of each, so this is only what a broken one falls back to.
const DEFAULT_PORT: u16 = 1820;

/// One answer into the inbox of the phone that asked, as a message of the seller's.
fn put_answer(dir: &Path, part: Text) -> bool {
    let message = Message { from: SELLER.into(), at: time(), content: Content::Text(part, None), remote: None };
    put(&dir.join(BOX), &message, (WAITING, FROM_ONE))
}
