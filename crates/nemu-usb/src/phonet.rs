//! Phonet over USB: messages between this computer and the servers inside a Nokia phone.
//!
//! A message is `1B`, receiver, sender, resource, length (2), then the two object numbers, a
//! transaction number, what the message is, and its content \[H\]. The phone is device 0 and a
//! computer 0x0C. One frame may take several packets, and one packet may have several frames.

use crate::{Finished, Link, Status, Transfer};

const USB: u8 = 0x1B;
const PHONE: u8 = 0;
const COMPUTER: u8 = 0x0C;
/// Before the content.
const HEADER: usize = 6;
/// Our object number, which answers carry.
const OBJECT: u8 = 1;
/// Reads that wait at the same time, one packet each: the phone need not end a message with a
/// short packet.
const READS: u64 = 4;

// transfer ids
const OPEN: u64 = 0;
const READ: u64 = 1;
const WRITE: u64 = READ + READS;

/// Take a message to the phone apart: its resource, what it is, and its content. `None` if the
/// bytes are not exactly one message as [`Phonet::send`] makes it.
pub(crate) fn sent(frame: &[u8]) -> Option<(u8, u8, &[u8])> {
    match *frame {
        [USB, PHONE, COMPUTER, resource, high, low, 0, OBJECT, _, kind, ref content @ ..] => {
            let length = usize::from(u16::from_be_bytes([high, low]));
            (length == content.len() + 4).then_some((resource, kind, content))
        }
        _ => None,
    }
}

/// A message from the phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub resource: u8,
    pub transaction: u8,
    pub kind: u8,
    pub content: Vec<u8>,
}

/// The phone has gone, or does not take messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Broken;

/// Where a phone has Phonet among its interfaces. Each model has other numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Function {
    pub control: u8,
    /// The interface with the endpoints, and the alternate setting in which it has them.
    pub data: u8,
    pub alternate: u8,
    pub to_phone: u8,
    pub from_phone: u8,
    /// The size of a packet from the phone.
    pub packet: usize,
}

/// The two bulk endpoints of a phone.
pub struct Phonet {
    to_phone: u8,
    from_phone: u8,
    packet: usize,
    open: bool,
    input: Vec<u8>,
    /// Sent once the endpoints exist.
    queue: Vec<Vec<u8>>,
    next: u64,
}

impl Function {
    /// Look for it in the descriptors of a configuration: a control interface of class 02/FE,
    /// whose union names the data interface. The data interface has endpoints only in another
    /// alternate setting.
    pub fn find<'a>(parts: impl Iterator<Item = (u8, &'a [u8])>) -> Option<Self> {
        let (mut control, mut union, mut data, mut setting) = (None, None, None, None);
        let (mut to_phone, mut from_phone) = (None, None);
        for (kind, d) in parts {
            match (kind, d) {
                (4, &[number, alternate, _, class, subclass, ..]) => {
                    control = ((class, subclass) == (2, 0xFE)).then_some(number);
                    setting = (data == Some(number)).then_some([number, alternate]).or(setting.filter(|_| from_phone.is_some()));
                    if data != Some(number) && from_phone.is_some() {
                        break;
                    }
                }
                (0x24, &[6, _, slave, ..]) if control.is_some() => (union, data) = (control, Some(slave)),
                (5, &[address, 2, low, high, ..]) if setting.is_some() => {
                    let size = usize::from(u16::from_le_bytes([low, high]) & 0x7FF);
                    if size == 0 {
                        continue; // nothing can go through it
                    }
                    if address & 0x80 != 0 {
                        from_phone = Some((address, size));
                    } else {
                        to_phone = Some(address);
                    }
                }
                _ => {}
            }
        }
        let ([data, alternate], (from_phone, packet)) = (setting?, from_phone?);
        Some(Function { control: union?, data, alternate, to_phone: to_phone?, from_phone, packet })
    }
}

impl Phonet {
    /// Open the function that is in these descriptors, if there is one.
    pub fn open<'a>(parts: impl Iterator<Item = (u8, &'a [u8])>, link: &mut dyn Link) -> Option<Self> {
        let Function { data, alternate, to_phone, from_phone, packet, .. } = Function::find(parts)?;
        link.submit(Transfer { id: OPEN, request: [1, 11, alternate, 0, data, 0, 0, 0], ..Default::default() });
        Some(Phonet { to_phone, from_phone, packet, open: false, input: Vec::new(), queue: Vec::new(), next: WRITE })
    }

    fn read(&self, id: u64, link: &mut dyn Link) {
        link.submit(Transfer { id, endpoint: self.from_phone, length: self.packet, ..Default::default() });
    }

    fn write(&mut self, data: Vec<u8>, link: &mut dyn Link) {
        link.submit(Transfer { id: self.next, endpoint: self.to_phone, data, end_with_empty: true, ..Default::default() });
        self.next += 1;
    }

    /// Send a message to the server for `resource`.
    pub fn send(&mut self, resource: u8, transaction: u8, kind: u8, content: &[u8], link: &mut dyn Link) {
        let length = (content.len() + 4) as u16;
        let mut frame = vec![USB, PHONE, COMPUTER, resource];
        frame.extend(length.to_be_bytes());
        frame.extend([0, OBJECT, transaction, kind]);
        frame.extend(content);
        if self.open {
            self.write(frame, link);
        } else {
            self.queue.push(frame);
        }
    }

    /// A transfer is over. Returns the messages that are complete now.
    pub fn finished(&mut self, finished: Finished, link: &mut dyn Link) -> Result<Vec<Message>, Broken> {
        if finished.status != Status::Done {
            return Err(Broken);
        }
        match finished.transfer.id {
            OPEN => {
                self.open = true;
                (READ..WRITE).for_each(|id| self.read(id, link));
                for frame in std::mem::take(&mut self.queue) {
                    self.write(frame, link);
                }
            }
            id if id < WRITE => {
                self.input.extend(&finished.transfer.data);
                self.read(id, link);
            }
            _ => {}
        }
        let mut messages = Vec::new();
        while let Some(message) = self.take()? {
            messages.extend(message);
        }
        Ok(messages)
    }

    /// The next frame, if it is complete; `Some(None)` if it is not for us.
    fn take(&mut self) -> Result<Option<Option<Message>>, Broken> {
        let &[start, receiver, _, resource, high, low, ..] = &self.input[..] else {
            return Ok(None);
        };
        if start != USB {
            return Err(Broken);
        }
        let end = HEADER + usize::from(u16::from_be_bytes([high, low]));
        if self.input.len() < end {
            return Ok(None);
        }
        let frame: Vec<u8> = self.input.drain(..end).skip(HEADER).collect();
        Ok(Some(match frame[..] {
            [_, _, transaction, kind, ref content @ ..] if receiver == COMPUTER => {
                Some(Message { resource, transaction, kind, content: content.to_vec() })
            }
            _ => None,
        }))
    }
}
