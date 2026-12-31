//! The Bluetooth range as something that the user sets up: which devices share it, and how one
//! is added. It belongs to this user's Nemu, not to a phone; the running phones follow it.
//!
//! Phones of this device are always in range of each other, with a key that nobody else has.
//! Only after another device was added does Nemu use a network, only while a phone with its
//! Bluetooth on is running, or a code is shown, and only the networks that the user has allowed.
//! The one in which a device is added counts as allowed; about any other the frontend asks.

use std::collections::HashMap;
use std::fs::{self, File};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use nemu_group::{Invitation, Joining, Key, Network, Progress, Reach};
use serde_json::{json, Map, Value};

use crate::complain::complain;
use crate::network::{Finder, Net};
use crate::storage::{reason, replace};

/// The key of the range, in Nemu's data folder.
const KEY: &str = "range.key";
/// The rest.
const FILE: &str = "range.json";
/// Between two looks for the networks of this device.
const LOOK: Duration = Duration::from_secs(5);
/// Between two steps of an invitation.
const STEP: Duration = Duration::from_millis(20);
/// Addresses that the user has entered, at most.
const ENTERED: usize = 8;
/// Addresses in VPNs where phones of other devices were, at most.
const MET: usize = 8;
/// Networks that are remembered. The oldest go first.
const KNOWN: usize = 100;
/// Characters in the name of a device, as many as another one shows.
const NAME: usize = 40;

/// What [`FILE`] says.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Settings {
    /// The name that the user gave this device; empty if none.
    name: String,
    /// Another device has the key too.
    shared: bool,
    /// The user has not switched the network off.
    on: bool,
    entered: Vec<Ipv4Addr>,
    /// Where other devices were in a VPN, which carries no calls to all. The last one last.
    met: Vec<Ipv4Addr>,
    /// The networks that the user was asked about, or in which a device was added.
    networks: Vec<Known>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Known {
    id: String,
    name: String,
    kind: String,
    allowed: bool,
}

impl Settings {
    /// `None`: nobody has asked the user.
    fn allows(&self, id: &str) -> Option<bool> {
        self.networks.iter().find(|k| k.id == id).map(|k| k.allowed)
    }
}

/// The range that a phone is in.
#[derive(Clone)]
pub(crate) struct Membership {
    pub key: Key,
    pub device: String,
    pub reach: Reach,
}

#[derive(Default)]
struct Cache {
    /// The files as they were read: when each was changed last.
    read: Option<([Option<SystemTime>; 2], Settings, Key)>,
}

/// The networks of this device.
#[derive(Default)]
struct Networks {
    now: Vec<Net>,
    looked: Option<Instant>,
    /// A thread is looking.
    busy: bool,
    /// The answers for networks that cannot be recognised later, until they change.
    answers: HashMap<(String, Ipv4Addr), bool>,
}

type Look = Box<dyn FnMut() -> Vec<Net> + Send>;

/// How this device is being added to the range of another one, or the other way round.
struct Exchange {
    side: Side,
    /// Those that the code was made for.
    networks: Vec<Net>,
    /// The other device, as soon as it is there.
    device: Option<(String, u32)>,
    /// The user of this one has answered.
    answer: Option<bool>,
    /// The key of another range than the present one: is that to be left?
    other: Option<Key>,
    /// The name of the network that leads to the other device but may not be used.
    through: Option<String>,
    end: Option<&'static str>,
}

enum Side {
    Shows(Invitation),
    Uses(Joining),
}

impl Side {
    /// The addresses of this device and the other one.
    fn ends(&self) -> Option<(Ipv4Addr, Ipv4Addr)> {
        match self {
            Side::Shows(invitation) => invitation.ends(),
            Side::Uses(joining) => joining.ends(),
        }
    }

    fn answer(&mut self, yes: bool) {
        match self {
            Side::Shows(invitation) => invitation.answer(yes),
            Side::Uses(joining) => joining.answer(yes),
        }
    }
}

/// See the module's description. For all phones in one data folder.
pub struct Sharing {
    folder: PathBuf,
    /// The name of this device as the system tells it.
    system_name: Mutex<String>,
    cache: Mutex<Cache>,
    exchange: Mutex<Option<Exchange>>,
    networks: Mutex<Networks>,
    /// What the frontend has said about them, see [`Sharing::give_networks`].
    finder: Arc<Mutex<Finder>>,
    /// Finds them.
    look: Mutex<Look>,
}

impl Sharing {
    /// `folder` is Nemu's data folder.
    pub fn new(folder: PathBuf) -> Arc<Self> {
        let finder: Arc<Mutex<Finder>> = Arc::default();
        let its = finder.clone();
        Self::with(folder, finder, Box::new(move || its.lock().unwrap().look()))
    }

    fn with(folder: PathBuf, finder: Arc<Mutex<Finder>>, look: Look) -> Arc<Self> {
        Arc::new(Sharing {
            folder,
            system_name: Mutex::new(host_name()),
            cache: Mutex::default(),
            exchange: Mutex::default(),
            networks: Mutex::default(),
            finder,
            look: Mutex::new(look),
        })
    }

    /// The frontend knows the networks: id, name, kind and address of each. For Android, which tells
    /// the name of a Wi-Fi only to an app with a permission. Say it again after each change.
    pub fn give_networks(&self, given: Vec<(String, String, String, Ipv4Addr)>) {
        self.finder.lock().unwrap().give(given);
        self.look_now();
    }

    /// The name of this device until the user chooses one.
    pub fn set_system_name(&self, name: &str) {
        *self.system_name.lock().unwrap() = tidy(name);
    }

    fn times(&self) -> [Option<SystemTime>; 2] {
        [KEY, FILE].map(|name| fs::metadata(self.folder.join(name)).and_then(|m| m.modified()).ok())
    }

    /// The files, read again only if they have changed, also by another process.
    fn read(&self) -> Result<(Settings, Key), String> {
        let mut cache = self.cache.lock().unwrap();
        let times = self.times();
        if let Some((_, settings, key)) = cache.read.as_ref().filter(|r| r.0 == times && times[0].is_some()) {
            return Ok((settings.clone(), key.clone()));
        }
        fs::create_dir_all(&self.folder).map_err(|e| reason(&e))?;
        let key = Key::load_or_create(&self.folder.join(KEY)).map_err(|e| reason(&e))?;
        // Without the file, or with a damaged one, nothing is open.
        let file = fs::read(self.folder.join(FILE)).ok();
        let d: Map<String, Value> = file.and_then(|f| serde_json::from_slice(&f).ok()).unwrap_or_default();
        let is = |key| d.get(key) == Some(&Value::Bool(true));
        let list = |key| d.get(key).and_then(Value::as_array).into_iter().flatten();
        let addresses = |key| list(key).filter_map(|a| a.as_str()?.parse().ok()).collect();
        let known = |k: &Value| {
            let text = |key| k.get(key).and_then(Value::as_str).map(str::to_owned);
            Some(Known { id: text("id")?, name: text("name")?, kind: text("kind")?, allowed: k.get("allowed")?.as_bool()? })
        };
        let settings = Settings {
            name: tidy(d.get("name").and_then(Value::as_str).unwrap_or_default()),
            shared: is("shared"),
            on: is("on"),
            entered: addresses("entered"),
            met: addresses("met"),
            networks: list("networks").filter_map(known).collect(),
        };
        cache.read = Some((times, settings.clone(), key.clone()));
        Ok((settings, key))
    }

    /// Change the settings, and the key if there is another one.
    fn edit(&self, key: Option<&Key>, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let failed = |e| reason(&e);
        let (_, present) = self.read()?;
        let lock = File::options().create(true).truncate(false).write(true).open(self.folder.join("range.edit"));
        let lock = lock.map_err(failed)?;
        lock.lock().map_err(failed)?;
        let (mut s, _) = self.read()?;
        change(&mut s);
        let more = s.networks.len().saturating_sub(KNOWN);
        s.networks.drain(..more);
        let known = |k: &Known| json!({"id": k.id, "name": k.name, "kind": k.kind, "allowed": k.allowed});
        let networks: Vec<_> = s.networks.iter().map(known).collect();
        let d = json!({
            "name": s.name, "shared": s.shared, "on": s.on,
            "entered": texts(&s.entered), "met": texts(&s.met), "networks": networks,
        });
        let text = d.to_string();
        // A new key is only of use to this device until the settings say that it is shared, so
        // whatever ends Nemu in between, nothing is open that should not be.
        if let Some(key) = key.filter(|k| **k != present) {
            replace(&self.folder.join(FILE), b"{}").map_err(failed)?;
            key.save(&self.folder.join(KEY)).map_err(failed)?;
        }
        replace(&self.folder.join(FILE), text.as_bytes()).map_err(failed)?;
        self.cache.lock().unwrap().read = None;
        Ok(())
    }

    fn device(&self, settings: &Settings) -> String {
        if settings.name.is_empty() { self.system_name.lock().unwrap().clone() } else { settings.name.clone() }
    }

    /// Look for the networks, which may take some hundred milliseconds.
    fn look_now(&self) -> Vec<Net> {
        let now = (self.look.lock().unwrap())();
        let mut networks = self.networks.lock().unwrap();
        networks.answers.retain(|(_, address), _| now.iter().any(|n| n.network.address == *address));
        (networks.now, networks.looked) = (now.clone(), Some(Instant::now()));
        now
    }

    /// The networks as they were some seconds ago. Takes no time.
    fn networks(self: &Arc<Self>) -> Vec<Net> {
        let mut networks = self.networks.lock().unwrap();
        if !networks.busy && networks.looked.is_none_or(|t| t.elapsed() >= LOOK) {
            let its = self.clone();
            let look = move || {
                its.look_now();
                its.networks.lock().unwrap().busy = false;
            };
            networks.busy = std::thread::Builder::new().name("nemu-networks".into()).spawn(look).is_ok();
        }
        networks.now.clone()
    }

    /// May phones use this network? `None`: nobody has asked the user.
    fn allowed(&self, settings: &Settings, net: &Net) -> Option<bool> {
        if net.id.is_empty() {
            let answers = &self.networks.lock().unwrap().answers;
            return answers.get(&(net.kind.clone(), net.network.address)).copied();
        }
        settings.allows(&net.id)
    }

    /// The user's answer about a network that this device is in, by its address; or about one that
    /// is remembered, by its id.
    pub fn allow(&self, network: &str, yes: bool) -> Result<(), String> {
        let now = self.networks.lock().unwrap().now.clone();
        match now.into_iter().find(|n| n.network.address.to_string() == network) {
            Some(net) => self.remember(net, yes),
            None => self.edit(None, |s| {
                s.networks.iter_mut().filter(|k| k.id == network).for_each(|k| k.allowed = yes);
            }),
        }
    }

    fn remember(&self, net: Net, yes: bool) -> Result<(), String> {
        if net.id.is_empty() {
            self.networks.lock().unwrap().answers.insert((net.kind, net.network.address), yes);
            return Ok(());
        }
        self.edit(None, |s| {
            s.networks.retain(|k| k.id != net.id);
            s.networks.push(Known { id: net.id, name: net.name, kind: net.kind, allowed: yes });
        })
    }

    /// Forget the answer about a network. In it, the user is asked again.
    pub fn forget(&self, id: &str) -> Result<(), String> {
        self.edit(None, |s| s.networks.retain(|k| k.id != id))
    }

    /// Where the phones are now. Cheap enough to ask every second.
    pub(crate) fn place(self: &Arc<Self>) -> Option<Membership> {
        if cfg!(target_family = "wasm") {
            return None; // no other device can be reached from a page
        }
        let (settings, key) = self.read().inspect_err(|e| complain(format_args!("Bluetooth range: {e}"))).ok()?;
        let reach = if settings.shared && settings.on {
            let mut networks: Vec<_> = self.networks();
            networks.retain(|n| self.allowed(&settings, n) == Some(true));
            // The last ones first: there is only room for some.
            let vpn = |a: &&Ipv4Addr| networks.iter().any(|n| n.kind == "vpn" && within(&n.network, **a));
            let met = settings.met.iter().rev().filter(vpn);
            let mut addresses: Vec<_> = settings.entered.iter().chain(met).copied().collect();
            addresses.dedup();
            addresses.truncate(ENTERED);
            Reach { networks: networks.into_iter().map(|n| n.network).collect(), addresses }
        } else {
            Reach::default()
        };
        Some(Membership { key, device: self.device(&settings), reach })
    }

    /// Phones of other devices say that they are at these addresses. Those in a VPN are kept.
    pub(crate) fn met(&self, addresses: &[Ipv4Addr]) {
        let Ok((settings, _)) = self.read() else { return };
        let vpns: Vec<_> = self.networks.lock().unwrap().now.iter().filter(|n| n.kind == "vpn").map(|n| n.network).collect();
        let new = |a: &&Ipv4Addr| vpns.iter().any(|n| within(n, **a) && n.address != **a) && !settings.met.contains(a);
        let mut new: Vec<_> = addresses.iter().filter(new).copied().collect();
        // More than there is room for would push each other out for ever.
        new.truncate(MET.saturating_sub(addresses.iter().filter(|a| settings.met.contains(a)).count()));
        if settings.shared && !new.is_empty() {
            let done = self.edit(None, |s| {
                s.met.sort_by_key(|a| addresses.contains(a)); // who is there goes last
                s.met.extend(&new);
                let more = s.met.len().saturating_sub(MET);
                s.met.drain(..more);
            });
            let _ = done.inspect_err(|e| complain(format_args!("Bluetooth range: {e}")));
        }
    }

    /// What the user has set up: `device`, the name of this one; `shared`, whether another device
    /// was added; `on`; the `networks` that this device is in, with `allowed`, which is null if the user
    /// was not asked yet; those that are `known`; and the addresses of others that were `entered`.
    pub fn list(&self) -> Result<Value, String> {
        let (settings, _) = self.read()?;
        let networks: Vec<_> = self
            .look_now()
            .iter()
            .map(|n| {
                let allowed = self.allowed(&settings, n);
                json!({"id": n.id, "name": n.name, "kind": n.kind, "address": n.network.address.to_string(), "allowed": allowed})
            })
            .collect();
        let known = |k: &Known| json!({"id": k.id, "name": k.name, "kind": k.kind, "allowed": k.allowed});
        let known: Vec<_> = settings.networks.iter().map(known).collect();
        Ok(json!({
            "device": self.device(&settings), "shared": settings.shared, "on": settings.on,
            "networks": networks, "known": known, "entered": texts(&settings.entered),
        }))
    }

    /// The name of this device that others see. Empty: that of the system.
    pub fn set_name(&self, name: &str) -> Result<(), String> {
        self.edit(None, |s| s.name = tidy(name))
    }

    /// Use the network, or stay out of it without leaving the range.
    pub fn set_on(&self, on: bool) -> Result<(), String> {
        if !on {
            self.end_exchange();
        }
        self.edit(None, |s| s.on = on)
    }

    /// Look for other devices of the range at this address, too.
    pub fn enter(&self, address: &str) -> Result<(), String> {
        let address: Option<Ipv4Addr> = address.trim().parse().ok();
        let vpn = |a: &Ipv4Addr| within(&Network { address: [100, 64, 0, 0].into(), prefix: 10, vpn: false }, *a);
        let local = address.filter(|a| a.is_private() || a.is_link_local() || vpn(a));
        let address = local.ok_or("This is not an address in a local network.")?;
        self.edit(None, |s| {
            s.entered.retain(|a| *a != address);
            s.entered.push(address);
            let more = s.entered.len().saturating_sub(ENTERED);
            s.entered.drain(..more);
        })
    }

    /// Leave the range. The key is replaced, so this device can only come back if it is added
    /// again. The phones here lose their connections, and find each other again at once. The
    /// answers about networks stay.
    pub fn leave(&self) -> Result<(), String> {
        self.end_exchange(); // it would give away the old key, or bring it back
        self.edit(Some(&Key::random()), |s| {
            (s.shared, s.entered, s.met) = (false, Vec::new(), Vec::new());
        })
    }

    fn exchange(&self) -> MutexGuard<'_, Option<Exchange>> {
        self.exchange.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Show a code for another device. What was shown before ends.
    pub fn show_code(self: &Arc<Self>) -> Result<(), String> {
        let (group, device, networks) = self.begin()?;
        let open: Vec<_> = networks.iter().map(|n| n.network).collect();
        let invitation = Invitation::new(&open, group, &device).map_err(|e| reason(&e))?;
        self.run(Side::Shows(invitation), networks)
    }

    /// Use the code or link that another device shows. False if it is none.
    pub fn use_code(self: &Arc<Self>, link: &str) -> Result<bool, String> {
        let (group, device, networks) = self.begin()?;
        let open: Vec<_> = networks.iter().map(|n| n.network).collect();
        let Ok(joining) = Joining::new(link, &open, group, &device) else { return Ok(false) };
        self.run(Side::Uses(joining), networks)?;
        Ok(true)
    }

    /// With the networks for a code: not those that the user has refused, and a VPN only if he has
    /// allowed it.
    fn begin(&self) -> Result<(Option<Key>, String, Vec<Net>), String> {
        let (settings, key) = self.read()?;
        let mut networks = self.look_now();
        networks.retain(|n| self.allowed(&settings, n).unwrap_or(n.kind != "vpn"));
        if networks.is_empty() {
            return Err("This device is not in a network that Nemu may use.".into());
        }
        Ok((settings.shared.then_some(key), self.device(&settings), networks))
    }

    fn run(self: &Arc<Self>, side: Side, networks: Vec<Net>) -> Result<(), String> {
        let new = Exchange { side, networks, device: None, answer: None, other: None, through: None, end: None };
        let old = self.exchange().replace(new);
        if old.is_some_and(|e| e.end.is_none()) {
            return Ok(()); // its thread goes on with the new one
        }
        let its = self.clone();
        let work = move || {
            while its.step() {
                std::thread::sleep(STEP);
            }
        };
        let thread = std::thread::Builder::new().name("nemu-range".into()).spawn(work);
        thread.map(drop).map_err(|e| {
            *self.exchange() = None;
            reason(&e)
        })
    }

    /// False if there is nothing more to do.
    fn step(self: &Arc<Self>) -> bool {
        let networks = self.networks();
        let mut exchange = self.exchange();
        let Some(e) = exchange.as_mut().filter(|e| e.end.is_none()) else { return false };
        let progress = match &mut e.side {
            Side::Shows(invitation) => invitation.poll(),
            Side::Uses(joining) => joining.poll(),
        };
        e.end = match progress {
            // The address in the code is gone.
            Progress::Waiting if !e.networks.iter().all(|n| networks.contains(n)) => {
                if let Side::Shows(invitation) = &mut e.side {
                    invitation.close();
                }
                Some("networkChanged")
            }
            Progress::Waiting => None,
            // The system chooses the way to the other device, also through a VPN or a network that
            // the user has refused.
            Progress::Met { .. } if e.side.ends().is_some_and(|(own, _)| e.networks.iter().all(|n| n.network.address != own)) => {
                let through = networks.iter().find(|n| e.side.ends().is_some_and(|(own, _)| own == n.network.address));
                e.through = through.map(|n| n.name.clone());
                e.side.answer(false);
                Some("notAllowed")
            }
            Progress::Met { name, check } => {
                e.device = Some((name, check));
                None
            }
            Progress::Joined(_) if e.other.is_some() => None, // the user has to say what counts
            Progress::Joined(key) => match self.read() {
                Ok((settings, own)) if settings.shared && own != key => {
                    e.other = Some(key);
                    None
                }
                _ => Some(self.join(&key, &e.side, &e.networks)),
            },
            Progress::NotAllowed(own) => {
                e.through = networks.iter().find(|n| n.network.address == own).map(|n| n.name.clone());
                Some("notAllowed")
            }
            Progress::Refused => Some("refused"),
            Progress::Contested => Some("contested"),
            Progress::Lost => Some("lost"),
            Progress::Expired => Some("expired"),
            Progress::OtherVersion => Some("otherVersion"),
        };
        e.end.is_none()
    }

    fn join(&self, key: &Key, side: &Side, networks: &[Net]) -> &'static str {
        let ends = side.ends();
        let done = self.edit(Some(key), |s| (s.shared, s.on) = (true, true));
        // The user has just used this network for it.
        let done = done.and_then(|()| ends.map_or(Ok(()), |(own, other)| {
            // the one that the code was for, even if this device has just moved to another one
            if let Some(net) = networks.iter().find(|n| n.network.address == own) {
                self.remember(net.clone(), true)?;
            }
            self.met(&[other]);
            Ok(())
        }));
        done.inspect_err(|e| complain(format_args!("Bluetooth range: {e}"))).map_or("notSaved", |()| "added")
    }

    /// The user's answer to the state `met`, whether the numbers match, or to `leave`, whether to
    /// leave the present range for the other one.
    pub fn answer(&self, yes: bool) {
        let mut exchange = self.exchange();
        let Some(e) = exchange.as_mut().filter(|e| e.end.is_none()) else { return };
        if let Some(key) = e.other.take() {
            e.end = Some(if yes { self.join(&key, &e.side, &e.networks) } else { "kept" });
        } else if e.device.is_some() && e.answer.is_none() {
            e.answer = Some(yes);
            e.side.answer(yes);
        }
    }

    /// End it, whatever its state is. The other device hears of it.
    pub fn end_exchange(&self) {
        self.answer(false);
        *self.exchange() = None;
    }

    /// How it goes on, or `None` if there is nothing. Ask several times a second.
    pub fn exchange_state(&self) -> Option<Value> {
        let exchange = self.exchange();
        let e = exchange.as_ref()?;
        let state = match (e.end, &e.other, &e.device, e.answer) {
            (Some(end), ..) => end,
            (_, Some(_), ..) => "leave",
            (.., Some(_), Some(true)) => "agreed",
            (.., Some(_), _) => "met",
            _ => "waiting",
        };
        let mut shown = json!({"state": state});
        if let (Side::Shows(invitation), "waiting") = (&e.side, state) {
            shown["link"] = invitation.link().into();
            shown["secondsLeft"] = invitation.time_left().as_secs().into();
        }
        if let Some((name, check)) = &e.device {
            shown["device"] = name.as_str().into();
            shown["number"] = format!("{check:06}").into();
        }
        if let Some(network) = &e.through {
            shown["network"] = network.as_str().into();
        }
        if state == "refused" {
            shown["byUser"] = (e.answer == Some(false)).into();
        }
        Some(shown)
    }
}

fn within(network: &Network, address: Ipv4Addr) -> bool {
    let mask = u32::MAX.checked_shl(32 - u32::from(network.prefix)).unwrap_or(0);
    (network.address.to_bits() ^ address.to_bits()) & mask == 0
}

fn texts(addresses: &[Ipv4Addr]) -> Vec<String> {
    addresses.iter().map(Ipv4Addr::to_string).collect()
}

fn tidy(name: &str) -> String {
    name.trim().chars().filter(|c| !c.is_control()).take(NAME).collect()
}

/// What the system calls this computer, as far as that is easy to find out.
fn host_name() -> String {
    let file = |path| fs::read_to_string(path).ok();
    let name = std::env::var("COMPUTERNAME").ok().or_else(|| file("/proc/sys/kernel/hostname"));
    let name = tidy(&name.unwrap_or_default());
    if name.is_empty() || name == "localhost" { "Computer".into() } else { name }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Device(Arc<Sharing>);

    impl Drop for Device {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.folder);
        }
    }

    fn net(id: &str, kind: &str, address: [u8; 4], prefix: u8) -> Net {
        let network = Network { address: address.into(), prefix, vpn: false };
        Net { id: id.into(), name: id.to_uppercase(), kind: kind.into(), network }
    }

    fn open_in(name: &str, nets: Arc<Mutex<Vec<Net>>>) -> Arc<Sharing> {
        let folder = std::env::temp_dir().join(format!("nemu-range-{name}-{}", std::process::id()));
        Sharing::with(folder, Arc::default(), Box::new(move || nets.lock().unwrap().clone()))
    }

    /// Codes need one of 8 ports of this computer, so the tests that show some take turns.
    fn my_turn() -> MutexGuard<'static, ()> {
        static TURN: Mutex<()> = Mutex::new(());
        TURN.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A new device in a network that only this computer has.
    fn device(name: &str) -> Device {
        let nets = Arc::new(Mutex::new(vec![net("home", "ethernet", [127, 0, 0, 1], 8)]));
        let sharing = open_in(name, nets);
        let _ = fs::remove_dir_all(&sharing.folder);
        sharing.set_system_name(name);
        Device(sharing)
    }

    impl Device {
        fn state(&self) -> String {
            self.0.exchange_state().unwrap()["state"].as_str().unwrap().into()
        }

        fn until(&self, state: &str) -> Value {
            let begin = Instant::now();
            while self.state() != state {
                assert!(begin.elapsed() < Duration::from_secs(10), "{} instead of {state}", self.state());
                std::thread::sleep(Duration::from_millis(2));
            }
            self.0.exchange_state().unwrap()
        }

        fn key(&self) -> Key {
            self.0.place().unwrap().key
        }

        fn open(&self) -> bool {
            self.0.place().unwrap().reach != Reach::default()
        }
    }

    /// Up to the numbers.
    fn meet(shows: &Device, uses: &Device) {
        shows.0.show_code().unwrap();
        let link = shows.until("waiting")["link"].as_str().unwrap().to_owned();
        assert!(uses.0.use_code(&link).unwrap());
        let (a, b) = (shows.until("met"), uses.until("met"));
        assert_eq!((&a["device"], &b["device"]), (&uses.0.list().unwrap()["device"], &shows.0.list().unwrap()["device"]));
        assert_eq!(a["number"], b["number"]);
    }

    fn add(shows: &Device, uses: &Device) {
        meet(shows, uses);
        uses.0.answer(true);
        assert_eq!(uses.state(), "agreed");
        shows.0.answer(true);
        shows.until("added");
    }

    #[test]
    fn the_network_is_used_only_for_devices_that_were_added() {
        let _turn = my_turn();
        let (a, b) = (device("range-a"), device("range-b"));
        assert!(!a.open() && !b.open() && a.key() != b.key());
        a.0.set_on(true).unwrap();
        a.0.enter("192.168.1.7").unwrap();
        assert!(!a.open(), "nobody was added yet");
        assert!(a.0.enter("8.8.8.8").is_err() && a.0.enter("x").is_err());

        meet(&a, &b);
        a.0.answer(true);
        assert_eq!(a.state(), "agreed");
        b.0.answer(false);
        assert_eq!((&b.until("refused")["byUser"], &a.until("refused")["byUser"]), (&json!(true), &json!(false)));
        assert!(!a.open() && !b.open());

        let before = a.key();
        b.0.set_name(" Tablet\n ").unwrap();
        add(&a, &b);
        b.until("added");
        assert!(a.open() && b.open() && a.key() == b.key() && a.key() != before);

        // the switch keeps the key, and it is still there after a start
        b.0.set_on(false).unwrap();
        assert!(!b.open() && a.key() == b.key());
        b.0.set_on(true).unwrap();
        let again = open_in("range-b", Arc::new(Mutex::new(b.0.look_now())));
        again.look_now();
        assert_eq!(again.list().unwrap()["device"], "Tablet");
        assert!(again.place().unwrap().key == a.key() && again.place().unwrap().reach != Reach::default());

        // another program changes it
        again.leave().unwrap();
        assert!(!b.open() && a.key() != b.key() && a.open());
        // and a damaged file opens nothing
        fs::write(a.0.folder.join(FILE), b"{\"shared\": tr").unwrap();
        assert!(!a.open());
    }

    #[test]
    fn a_range_is_left_only_after_a_question() {
        let _turn = my_turn();
        let [a, b, c, d] = ["leave-a", "leave-b", "leave-c", "leave-d"].map(device);
        add(&a, &b);
        add(&c, &d);
        let (first, second) = (a.key(), c.key());
        for yes in [false, true] {
            add(&c, &a);
            a.until("leave");
            assert!(a.key() == first, "not yet");
            a.0.answer(yes);
            assert_eq!(a.state(), if yes { "added" } else { "kept" });
            assert!(a.key() == if yes { second.clone() } else { first.clone() });
        }
        // the same range again is no question
        add(&c, &a);
        a.until("added");
    }

    #[test]
    fn a_page_that_closes_ends_it_for_both() {
        let _turn = my_turn();
        let (a, b) = (device("end-a"), device("end-b"));
        assert!(!a.0.use_code("https://example.com").unwrap() && a.0.exchange_state().is_none());
        meet(&a, &b);
        b.0.end_exchange();
        assert!(b.0.exchange_state().is_none());
        assert_eq!(a.until("refused")["byUser"], false);
        // the next code works
        add(&b, &a);
        a.until("added");
    }

    fn addresses(sharing: &Arc<Sharing>) -> Vec<Ipv4Addr> {
        sharing.look_now();
        sharing.place().unwrap().reach.networks.iter().map(|n| n.address).collect()
    }

    #[test]
    fn only_networks_that_the_user_allows_are_used() {
        let _turn = my_turn();
        let nets = Arc::new(Mutex::new(vec![net("home", "wifi", [127, 0, 0, 1], 8)]));
        let a = Device(open_in("nets-a", nets.clone()));
        let _ = fs::remove_dir_all(&a.0.folder);
        let b = device("nets-b");
        add(&a, &b);
        b.until("added");
        assert_eq!(addresses(&a.0), [Ipv4Addr::LOCALHOST], "where the device was added");

        // another network is asked about, and remembered
        let (cafe, home) = (net("cafe", "wifi", [192, 168, 1, 20], 24), nets.lock().unwrap()[0].clone());
        *nets.lock().unwrap() = vec![cafe.clone()];
        assert!(addresses(&a.0).is_empty());
        assert_eq!(a.0.list().unwrap()["networks"][0]["allowed"], Value::Null);
        a.0.allow("192.168.1.20", false).unwrap();
        assert!(addresses(&a.0).is_empty() && a.0.show_code().is_err());
        assert_eq!(a.0.list().unwrap()["networks"][0]["allowed"], false);
        a.0.allow("cafe", true).unwrap();
        assert_eq!(addresses(&a.0), [cafe.network.address]);
        // the same address in another network is another network
        *nets.lock().unwrap() = vec![net("hotel", "wifi", [192, 168, 1, 20], 24)];
        assert!(addresses(&a.0).is_empty());
        *nets.lock().unwrap() = vec![cafe.clone(), home.clone()];
        assert_eq!(addresses(&a.0).len(), 2);
        a.0.forget("cafe").unwrap();
        assert_eq!(addresses(&a.0), [home.network.address]);
        assert_eq!(a.0.list().unwrap()["known"].as_array().unwrap().len(), 1);

        // one that cannot be recognised is asked about each time
        let unknown = net("", "ethernet", [10, 0, 0, 5], 24);
        *nets.lock().unwrap() = vec![unknown.clone()];
        a.0.look_now();
        a.0.allow("10.0.0.5", true).unwrap();
        assert_eq!(addresses(&a.0), [unknown.network.address]);
        *nets.lock().unwrap() = vec![home];
        assert_eq!(addresses(&a.0).len(), 1);
        *nets.lock().unwrap() = vec![unknown];
        assert!(addresses(&a.0).is_empty());
    }

    #[test]
    fn a_vpn_is_used_after_a_question_and_its_addresses_are_kept() {
        let _turn = my_turn();
        let nets = Arc::new(Mutex::new(vec![net("home", "wifi", [127, 0, 0, 1], 8), net("vpn:wg0", "vpn", [100, 64, 0, 1], 10)]));
        let a = Device(open_in("vpn-a", nets.clone()));
        let _ = fs::remove_dir_all(&a.0.folder);
        let b = device("vpn-b");
        a.0.show_code().unwrap();
        assert!(!a.until("waiting")["link"].as_str().unwrap().contains("100.64"), "not without a question");
        add(&a, &b);
        a.0.met(&[[192, 168, 1, 7].into(), [100, 64, 0, 9].into(), [100, 64, 0, 1].into()]);
        assert!(addresses(&a.0) == [Ipv4Addr::LOCALHOST] && a.0.place().unwrap().reach.addresses.is_empty());
        a.0.allow("100.64.0.1", true).unwrap();
        assert_eq!(addresses(&a.0).len(), 2);
        assert_eq!(a.0.place().unwrap().reach.addresses, [Ipv4Addr::new(100, 64, 0, 9)]);
        for n in 10..30 {
            a.0.met(&[[100, 64, 0, n].into()]);
        }
        let kept = a.0.place().unwrap().reach.addresses;
        assert_eq!((kept.len(), kept[0]), (MET, Ipv4Addr::new(100, 64, 0, 29)));
        a.0.leave().unwrap();
        assert!(a.0.read().unwrap().0.met.is_empty());
    }

    /// The way to the device that shows the code leads through a VPN, or a network that was refused.
    #[test]
    fn a_code_opens_no_other_network() {
        let _turn = my_turn();
        let lo = |id: &str, kind: &str| net(id, kind, [127, 0, 0, 1], 8);
        for (through, answer) in [(lo("vpn:wg0", "vpn"), None), (lo("cafe", "wifi"), Some(false))] {
            let nets = Arc::new(Mutex::new(vec![through.clone(), net("home", "wifi", [192, 168, 1, 20], 24)]));
            let (a, b) = (device("way-a"), Device(open_in("way-b", nets)));
            let _ = fs::remove_dir_all(&b.0.folder);
            if let Some(answer) = answer {
                b.0.look_now();
                b.0.allow("127.0.0.1", answer).unwrap();
            }
            a.0.show_code().unwrap();
            assert!(b.0.use_code(a.until("waiting")["link"].as_str().unwrap()).unwrap());
            assert_eq!(b.until("notAllowed")["network"], through.name);
            assert_eq!(a.state(), "waiting", "nobody was there");
            assert_eq!(b.0.list().unwrap()["networks"][0]["allowed"], json!(answer));
            assert!(!b.open());
        }
    }

    fn port_is_open(link: &Value) -> bool {
        let at: std::net::SocketAddr = link.as_str().unwrap().rsplit('/').next().unwrap().parse().unwrap();
        std::net::TcpStream::connect(at).is_ok()
    }

    #[test]
    fn a_code_ends_with_its_network_the_switch_and_the_range() {
        let _turn = my_turn();
        let nets = Arc::new(Mutex::new(vec![net("home", "wifi", [127, 0, 0, 9], 8)]));
        let a = Device(open_in("code-a", nets.clone()));
        let _ = fs::remove_dir_all(&a.0.folder);
        a.0.show_code().unwrap();
        let link = a.until("waiting")["link"].take();
        assert!(port_is_open(&link));
        *nets.lock().unwrap() = vec![net("cafe", "wifi", [127, 0, 0, 9], 8)];
        a.0.look_now();
        a.until("networkChanged");
        assert!(!port_is_open(&link));
        for end in [|a: &Device| a.0.set_on(false).unwrap(), |a: &Device| a.0.leave().unwrap()] {
            a.0.show_code().unwrap();
            let link = a.until("waiting")["link"].take();
            end(&a);
            assert!(a.0.exchange_state().is_none() && !port_is_open(&link));
        }
    }

    #[test]
    fn too_many_addresses_are_not_written_again_and_again() {
        let a = Device(open_in("met-a", Arc::new(Mutex::new(vec![net("vpn:wg0", "vpn", [100, 64, 0, 1], 10)]))));
        let _ = fs::remove_dir_all(&a.0.folder);
        a.0.edit(None, |s| (s.shared, s.on) = (true, true)).unwrap();
        a.0.look_now();
        let all: Vec<_> = (10..19).map(|n| [100, 64, 0, n].into()).collect();
        a.0.met(&[[100, 64, 0, 99].into()]);
        a.0.met(&all);
        a.0.met(&all);
        let before = a.0.read().unwrap().0.met;
        a.0.met(&all);
        assert_eq!((a.0.read().unwrap().0.met, before.len()), (before.clone(), MET));
        assert!(before.iter().all(|a| all.contains(a)));
    }

    #[test]
    fn a_network_that_comes_in_between_is_not_allowed() {
        let _turn = my_turn();
        let nets = Arc::new(Mutex::new(vec![net("home", "wifi", [127, 0, 0, 1], 8)]));
        let (a, b) = (Device(open_in("between-a", nets.clone())), device("between-b"));
        let _ = fs::remove_dir_all(&a.0.folder);
        meet(&a, &b);
        *nets.lock().unwrap() = vec![net("cafe", "wifi", [127, 0, 0, 1], 8)];
        a.0.look_now();
        a.0.answer(true);
        b.0.answer(true);
        a.until("added");
        let known = a.0.list().unwrap()["known"].take();
        assert_eq!((known.as_array().unwrap().len(), &known[0]["id"]), (1, &json!("home")));
        assert!(!a.open());
    }
}
