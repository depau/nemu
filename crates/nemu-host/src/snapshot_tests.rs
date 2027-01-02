use super::*;
use crate::machine::AnyMachine;
use crate::storage::{Rest, testing::{self, Temp}};

/// For what has to happen at some time: no test is about how long it takes, and the computer may have much else to do.
const PATIENCE: Duration = Duration::from_secs(60);

fn image() -> Vec<u8> {
    let mut image = vec![0xFF; 2 << 20];
    // b . : no firmware or private phone contents are needed for storage transactions.
    image[0x40..0x44].copy_from_slice(&0xEAFF_FFFE_u32.to_be_bytes());
    image
}

fn settings() -> Settings {
    Settings { identity: Default::default(), fake_sim: true, fake_network: false,
        internet: false, adapter: None, https_proxy: false, simplify_pages: false, net_monitor: None }
}

pub(in crate::phone) struct OwnerState {
    settings: Mutex<Settings>,
    model: Mutex<Arc<Model>>,
    number: Mutex<Option<String>>,
    /// A folder with firmware, for the phones of the other family.
    firmware: Mutex<Option<std::path::PathBuf>>,
}

/// Its model is the last thing that a start asks for before it loads the phone: a test can hold it up there.
struct TestOwner(Arc<OwnerState>);

impl OwnerState {
    /// The settings after this change.
    pub(in crate::phone) fn switch(&self, change: impl FnOnce(&mut Settings)) -> Settings {
        let mut settings = self.settings.lock().unwrap();
        change(&mut settings);
        settings.clone()
    }
}

impl Owner for TestOwner {
    fn settings(&self) -> Result<Settings, String> { Ok(self.0.settings.lock().unwrap().clone()) }
    fn boots(&self) -> Result<Settings, String> { self.settings() }
    fn took_monitor(&self, held: bool) { self.0.settings.lock().unwrap().net_monitor.take_if(|&mut chosen| chosen == held); }
    fn restored_settings(&self, restored: SnapshotSettings) -> Result<Settings, String> {
        let mut settings = self.0.settings.lock().unwrap();
        settings.fake_sim = restored.fake_sim;
        settings.fake_network = restored.fake_network;
        Ok(settings.clone())
    }
    fn model(&self) -> Result<Arc<Model>, String> { Ok(self.0.model.lock().unwrap().clone()) }
    fn firmware(&self) -> Result<Vec<PathBuf>, String> {
        let folder = self.0.firmware.lock().unwrap().clone();
        let model = self.0.model.lock().unwrap().clone();
        match folder {
            Some(folder) => crate::firmware::newest_in(&folder, &model),
            None => Err("test phone already has storage".into()),
        }
    }
    fn jit(&self) -> bool { false }
    fn quick_start(&self) -> bool { false }
    fn number(&self) -> Option<String> { self.0.number.lock().unwrap().clone() }
}

pub(in crate::phone) fn inspect<T: Send + 'static>(phone: &Phone, inspect: impl FnOnce(&mut Machine) -> T + Send + 'static) -> T {
    let (done, result) = mpsc::channel();
    phone.order(Order::Inspect(Box::new(move |machine| { let _ = done.send(inspect(machine)); })));
    result.recv_timeout(PATIENCE).expect("the runner answers")
}

fn stored(phone: &Phone) -> (Vec<u8>, Rest) {
    inspect(phone, |phone| {
        let (flash, rest) = phone.machine.saved();
        (flash.to_vec(), rest)
    })
}

pub(in crate::phone) fn initial(folder: &Path) {
    let storage = Storage::open(folder).unwrap();
    storage.save(&image(), &Rest { rtc: [32, 0, 0, 0], sim: None }, SystemTime::now(), &[]).unwrap();
}

pub(in crate::phone) fn open(folder: &Path) -> (Phone, Arc<OwnerState>) {
    let opened = boot(folder);
    ready(&opened.0);
    opened
}

/// It never stops starting without a picture, see [`ready`].
fn boot(folder: &Path) -> (Phone, Arc<OwnerState>) {
    let model = model::known("NHM-5").unwrap();
    let state = Arc::new(OwnerState { settings: Mutex::new(Settings::read(folder).unwrap().unwrap_or_else(settings)), model: Mutex::new(model.clone()), number: Mutex::new(None), firmware: Mutex::new(None) });
    let storage = Storage::open(folder).unwrap();
    let phone = Phone::of(model, storage, Files::default(), Box::new(TestOwner(state.clone()))).unwrap();
    phone.start();
    (phone, state)
}

fn ready(phone: &Phone) {
    let pixel = if phone.status().pictures == 0 { 2 } else { 4 };
    inspect(phone, move |phone| {
        let AnyMachine::Dct3(machine) = &mut phone.machine else { panic!("a 3310") };
        // Make its display nonempty so the normal runner reaches its running state.
        for (register, value) in [(0x6E, 0x20), (0x6E, 0x0C), (0x2E, 1), (0x33, pixel)] {
            machine.cpu.bus_mut().write8(0x2_0000 + (register ^ 3), value).unwrap();
        }
    });
    let until = Instant::now() + PATIENCE;
    let mut seen = 0;
    while !phone.status().state.awake() {
        assert!(Instant::now() < until, "the synthetic phone starts: {:?}", phone.status());
        seen = phone.wait_for_change(seen, Duration::from_millis(100)).unwrap();
    }
    phone.pause(true);
    inspect(phone, |_| ()); // A runner-order barrier, not a timed wait.
}

/// The keypad lines of a starting phone, as the phone itself sees them: one bit fewer for each
/// column that a key holds down.
pub(in crate::phone) fn columns(phone: &Phone) -> u8 {
    inspect(phone, |phone| {
        let AnyMachine::Dct3(machine) = &mut phone.machine else { panic!("a 3310") };
        machine.cpu.bus_mut().read8(0x2_0000 + (0x2A ^ 3)).unwrap()
    })
}

#[test]
fn a_key_while_starting_is_one_short_press() {
    let temp = Temp::new("host-key-starting");
    initial(&temp.0);
    let (phone, _) = boot(&temp.0);
    // So many that they are still waiting when we look. Nobody ever lets go of the key.
    for _ in 0..20 { phone.key(Key::Digit(5), true); }
    let waiting = phone.take_snapshot().unwrap();
    assert!(!waiting.input().keys.is_empty() && waiting.input().held.is_empty());
    // Each is let go by itself.
    let (until, mut seen) = (Instant::now() + 5 * PATIENCE, 0);
    loop {
        let now = phone.take_snapshot().unwrap();
        if now.input().keys.is_empty() && now.input().pressed.is_empty() { break; }
        assert!(Instant::now() < until, "the presses end by themselves");
        seen = phone.wait_for_change(seen, Duration::from_millis(10)).unwrap();
    }
    // The phone still reaches its running state, and takes keys as before.
    ready(&phone);
    let empty = columns(&phone);
    phone.pause(false);
    phone.key(Key::Digit(5), true);
    phone.key(Key::Digit(5), false);
    assert_eq!(columns(&phone), empty);
    phone.close();
}

fn change(phone: &Phone) {
    inspect(phone, |phone| {
        let AnyMachine::Dct3(machine) = &mut phone.machine else { panic!("a 3310") };
        let at = 0x3F_0000;
        for value in [0x40, 0x1234, 0xFF] {
            machine.cpu.bus_mut().write16(at, value).unwrap();
        }
        // Write a user contact through the SIM reader, not the host-owned directory helper.
        let mut record = [0xFF; 32];
        record[..5].copy_from_slice(b"Later");
        record[18..23].copy_from_slice(&[4, 0x81, 0x21, 0x43, 0xF5]);
        for apdu in [
            vec![0xA0, 0xA4, 0, 0, 2, 0x7F, 0x10],
            vec![0xA0, 0xA4, 0, 0, 2, 0x6F, 0x3A],
            [&[0xA0, 0xDC, 1, 4, 32][..], &record].concat(),
        ] {
            for part in apdu.chunks(16) {
                for &byte in part {
                    machine.cpu.bus_mut().write8(0x2_0000 + (0x36 ^ 3), byte).unwrap();
                }
                machine.cpu.bus_mut().write8(0x2_0000 + (0x3E ^ 3), 0).unwrap();
            }
        }
        machine.advance_clock(60);
        machine.run(4_815_000).unwrap(); // One guest second beyond the captured CPU/poll clock.
    });
}

#[test]
fn snapshot_files_survive_a_new_process_and_keep_automatic_undo() {
    let temp = Temp::new("snapshot-files-process");
    initial(&temp.0);
    for stage in ["save", "restore", "list"] {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "phone::snapshot::tests::snapshot_file_process_child", "--nocapture"])
            .env("NEMU_SNAPSHOT_FILE_DIR", &temp.0).env("NEMU_SNAPSHOT_FILE_STAGE", stage).status().unwrap();
        assert_eq!(status.code(), Some(0), "{stage}");
    }
}

#[test]
fn snapshot_files_stock_firmware_restarts_the_process_and_resumes_the_menu() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/nhm5/files/noki3310/3310 nr1 v5.79.fls");
    let Ok(mut image) = std::fs::read(&path) else { eprintln!("skipped: no {}", path.display()); return };
    image.truncate(0x1D_0000);
    image.resize(2 << 20, 0xFF);
    let temp = Temp::new("snapshot-files-stock");
    let storage = Storage::open(&temp.0).unwrap();
    storage.save(&image, &Rest { rtc: [32, 0, 0, 0], sim: None }, SystemTime::now(), &[]).unwrap();
    drop(storage);
    for stage in ["save", "restore"] {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "phone::snapshot::tests::snapshot_file_process_child", "--nocapture"])
            .env("NEMU_SNAPSHOT_FILE_DIR", &temp.0).env("NEMU_SNAPSHOT_FILE_STAGE", stage)
            .env("NEMU_SNAPSHOT_STOCK", "1").status().unwrap();
        assert_eq!(status.code(), Some(0), "{stage}");
    }
}

#[test]
fn snapshot_file_process_child() {
    let Some(folder) = std::env::var_os("NEMU_SNAPSHOT_FILE_DIR") else { return };
    let folder = PathBuf::from(folder);
    let (phone, _) = open(&folder);
    if std::env::var("NEMU_SNAPSHOT_FILE_STAGE").unwrap() == "save" {
        if std::env::var_os("NEMU_SNAPSHOT_STOCK").is_some() {
            inspect(&phone, |phone| {
                let AnyMachine::Dct3(machine) = &mut phone.machine else { unreachable!() };
                machine.run(20_000 * 4815).unwrap();
                machine.set_key("menu", true);
                machine.run(200 * 4815).unwrap();
                machine.set_key("menu", false);
                machine.run(300 * 4815).unwrap();
                assert!(!machine.lcd().to_string().trim().is_empty());
            });
        }
        let before = stored(&phone);
        let expected = inspect(&phone, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap());
        std::fs::write(folder.join("expected-machine"), expected).unwrap();
        std::fs::write(folder.join("expected-flash"), before.0).unwrap();
        let start = Instant::now();
        let saved = phone.save_snapshot().unwrap();
        eprintln!("snapshot file: {} bytes, save {:.3} ms", saved.bytes, start.elapsed().as_secs_f64() * 1000.0);
        std::fs::write(folder.join("capture-id"), saved.id).unwrap();
        change(&phone);
        phone.save_state().unwrap();
        std::process::exit(0);
    }
    if std::env::var("NEMU_SNAPSHOT_FILE_STAGE").unwrap() == "list" {
        // Listing many captures stays cheap: only the header, the picture and the table
        // of each file are read, never a section.
        let saved = phone.save_snapshot().unwrap();
        for n in 0..49 { std::fs::copy(folder.join(format!("snapshots/{}.snap", saved.id)),
            folder.join(format!("snapshots/{n:016x}-{}.snap", &saved.id[17..]))).unwrap(); }
        let start = Instant::now();
        let list = phone.snapshots().unwrap();
        eprintln!("snapshot list of {}: {:.3} ms", list.len(), start.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(list.len(), 51);
        assert!(list.iter().all(|s| s.unavailable.is_none()));
        return;
    }
    let id = std::fs::read_to_string(folder.join("capture-id")).unwrap();
    let later = stored(&phone);
    let start = Instant::now();
    assert_eq!(phone.restore_snapshot_file(&id, false).unwrap(), RestoreOutcome::Resumed);
    eprintln!("snapshot file: restore with durable undo {:.3} ms", start.elapsed().as_secs_f64() * 1000.0);
    let restored = inspect(&phone, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap());
    let expected = std::fs::read(folder.join("expected-machine")).unwrap();
    if restored != expected {
        let n = restored.iter().zip(&expected).position(|(a, b)| a != b).unwrap_or(0);
        panic!("guest state differs at {n}: restored {}, expected {}",
            String::from_utf8_lossy(&restored[n.saturating_sub(80)..(n+80).min(restored.len())]),
            String::from_utf8_lossy(&expected[n.saturating_sub(80)..(n+80).min(expected.len())]));
    }
    assert!(stored(&phone).0 == std::fs::read(folder.join("expected-flash")).unwrap());
    let list = phone.snapshots().unwrap();
    assert_eq!(list.len(), 2);
    assert!(list[0].automatic && !list[1].automatic);
    assert!(list.iter().all(|s| s.unavailable.is_none() && !s.picture.is_empty()));
    let automatic = list[0].id.clone();
    let undo_bytes = std::fs::read(folder.join("snapshots/automatic.snap")).unwrap();
    phone.restore_snapshot_file(&id, true).unwrap();
    assert_eq!(std::fs::read(folder.join("snapshots/automatic.snap")).unwrap(), undo_bytes);
    phone.close();
    let (phone, _) = open(&folder);
    phone.restore_snapshot_file(&automatic, false).unwrap();
    assert!(stored(&phone).0 == later.0, "automatic undo survives closing Nemu");
    let list = phone.snapshots().unwrap();
    assert_eq!(list.iter().filter(|s| s.automatic).count(), 1);
    let count = inspect(&phone, |p| p.machine.icount());
    phone.pause(false);
    let until = Instant::now() + PATIENCE;
    while inspect(&phone, |p| p.machine.icount()) == count {
        assert!(Instant::now() < until, "restored execution advances");
        std::thread::yield_now();
    }
    assert!(phone.status().state.awake(), "the restored machine runs on");
    phone.pause(true);
    inspect(&phone, |_| ());
    phone.delete_snapshot(&id).unwrap();
    assert!(phone.snapshots().unwrap().iter().all(|s| s.id != id));
    assert_eq!(phone.delete_snapshot("../phone.txt"), Err(SnapshotError::InvalidId));
    phone.close();
}

#[test]
fn snapshot_files_reject_damage_new_versions_and_other_phones_without_changes() {
    use sha2::{Digest, Sha256};
    let temp = Temp::new("snapshot-files-refuse");
    initial(&temp.0);
    let (phone, owner) = open(&temp.0);
    let first = phone.save_snapshot().unwrap();
    let second = phone.save_snapshot().unwrap();
    let list = phone.snapshots().unwrap();
    assert_eq!((&list[0].id, &list[1].id), (&second.id, &first.id));
    let path = temp.0.join("snapshots").join(format!("{}.snap", first.id));
    let original = std::fs::read(&path).unwrap();
    let before = inspect(&phone, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap());
    let disk = std::fs::read(temp.0.join("state/nor.bin")).unwrap();
    for variant in ["truncated", "flipped", "newer", "huge"] {
        let mut bytes = original.clone();
        let expected = match variant {
            "truncated" => { bytes.truncate(bytes.len() / 2); SnapshotError::Damaged }
            "flipped" => { let n = bytes.len() / 2; bytes[n] ^= 1; SnapshotError::Damaged }
            "newer" => {
                bytes[8..12].copy_from_slice(&3_u32.to_le_bytes());
                let n = bytes.len() - 32;
                let digest = Sha256::digest(&bytes[..n]);
                bytes[n..].copy_from_slice(&digest);
                SnapshotError::NewerFormat
            }
            _ => { bytes[48..56].copy_from_slice(&u64::MAX.to_le_bytes()); SnapshotError::Damaged }
        };
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(phone.restore_snapshot_file(&first.id, false), Err(expected.clone()), "{variant}");
        let listed = phone.snapshots().unwrap().into_iter().find(|s| s.id == first.id).unwrap();
        // Listing reads only the header, the picture and the table. Damage inside a section
        // is found only when the file is opened, so the list still shows such a capture.
        if variant != "flipped" { assert_eq!(listed.unavailable, Some(expected), "{variant}"); }
        else { assert_eq!(listed.unavailable, None); }
        if variant == "newer" { assert_eq!(listed.picture, first.picture); assert_eq!(listed.at, first.at); }
        assert_eq!(inspect(&phone, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap()), before);
        assert!(std::fs::read(temp.0.join("state/nor.bin")).unwrap() == disk);
        assert!(!temp.0.join("snapshots/automatic.snap").exists());
    }
    std::fs::write(&path, &original).unwrap();
    *owner.model.lock().unwrap() = model::known("RM-561").unwrap();
    assert_eq!(phone.restore_snapshot_file(&first.id, false), Err(SnapshotError::WrongModel));
    *owner.model.lock().unwrap() = model::known("NHM-5").unwrap();
    let other = Temp::new("snapshot-files-other");
    initial(&other.0);
    let (another, _) = open(&other.0);
    another.save_snapshot().unwrap(); // Give the other phone its own stable identity.
    std::fs::copy(&path, other.0.join("snapshots").join(format!("{}.snap", first.id))).unwrap();
    assert_eq!(another.restore_snapshot_file(&first.id, false), Err(SnapshotError::WrongPhone));
    assert_eq!(inspect(&phone, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap()), before);
    std::fs::create_dir(temp.0.join("snapshots/automatic.part")).unwrap();
    assert!(matches!(phone.restore_snapshot_file(&first.id, false), Err(SnapshotError::Io(_))),
        "no restore without a durable undo capture");
    assert_eq!(inspect(&phone, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap()), before);
    assert!(std::fs::read(temp.0.join("state/nor.bin")).unwrap() == disk);
    assert!(!temp.0.join("snapshots/automatic.snap").exists());
    phone.close();
    another.close();
}

#[test]
fn host_snapshot_restores_storage_and_returns_undo() {
    let temp = Temp::new("host-snapshot-undo");
    initial(&temp.0);
    let (phone, _) = open(&temp.0);
    let snapshot = phone.take_snapshot().unwrap();
    let before = stored(&phone);
    change(&phone);
    let later = stored(&phone);
    assert!(later.0 != before.0 && later.1 != before.1);
    let undo = phone.restore_snapshot(&snapshot).unwrap();
    let restored = stored(&phone);
    assert!(restored.0 == before.0);
    assert_eq!(restored.1, before.1);
    let count = inspect(&phone, |phone| phone.machine.icount());
    phone.pause(false);
    let until = Instant::now() + PATIENCE;
    let mut seen = 0;
    while inspect(&phone, |phone| phone.machine.icount()) == count {
        assert!(Instant::now() < until, "the restored phone goes on without stale host clock anchors");
        seen = phone.wait_for_change(seen, Duration::from_millis(100)).unwrap();
    }
    assert!(phone.status().state.awake());
    phone.pause(true);
    inspect(&phone, |_| ());
    drop(phone.restore_snapshot(&undo).unwrap());
    let restored = stored(&phone);
    assert!(restored.0 == later.0);
    assert_eq!(restored.1, later.1);
    phone.close();
}

#[test]
fn host_snapshot_survives_immediate_process_exit_without_another_save() {
    let temp = Temp::new("host-snapshot-exit");
    initial(&temp.0);
    let exit = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "phone::snapshot::tests::restore_then_exit_child", "--nocapture"])
        .env("NEMU_HOST_SNAPSHOT_DIR", &temp.0).status().unwrap();
    assert_eq!(exit.code(), Some(87));
    let storage = Storage::open(&temp.0).unwrap();
    let saved = storage.load().unwrap().unwrap();
    assert!(saved.flash == std::fs::read(temp.0.join("expected-flash")).unwrap());
    assert_eq!(saved.rest.sim, Some(std::fs::read(temp.0.join("expected-sim")).unwrap()));
    assert_eq!(saved.rest.rtc.map(u16::to_le_bytes).as_flattened(), &std::fs::read(temp.0.join("expected-clock")).unwrap());
}

#[test]
fn restore_then_exit_child() {
    let Some(folder) = std::env::var_os("NEMU_HOST_SNAPSHOT_DIR") else { return };
    let folder = PathBuf::from(folder);
    let (phone, _) = open(&folder);
    let snapshot = phone.take_snapshot().unwrap();
    let before = stored(&phone);
    std::fs::write(folder.join("expected-flash"), &before.0).unwrap();
    std::fs::write(folder.join("expected-sim"), before.1.sim.unwrap()).unwrap();
    std::fs::write(folder.join("expected-clock"), before.1.rtc.map(u16::to_le_bytes).as_flattened()).unwrap();
    change(&phone);
    phone.save_state().unwrap();
    drop(phone.restore_snapshot(&snapshot).unwrap());
    std::process::exit(87); // No Phone drop, normal shutdown or save after the restore.
}

#[test]
fn host_snapshot_keeps_host_choices_and_refuses_other_hardware() {
    let temp = Temp::new("host-snapshot-config");
    initial(&temp.0);
    let (phone, owner) = open(&temp.0);
    let snapshot = phone.take_snapshot().unwrap();
    let before = stored(&phone);
    let original = std::fs::read(temp.0.join("state/nor.bin")).unwrap();
    *owner.model.lock().unwrap() = model::known("RM-561").unwrap();
    assert!(phone.restore_snapshot(&snapshot).err().unwrap().contains("hardware settings changed"));
    *owner.model.lock().unwrap() = model::known("NHM-5").unwrap();
    assert!(phone.status().paused_by_user);
    assert!(stored(&phone).0 == before.0);
    assert!(std::fs::read(temp.0.join("state/nor.bin")).unwrap() == original);
    assert!(!temp.0.join("state.new").exists() && !temp.0.join("state.old").exists());
    // A changed display name is not a hardware change. Skin lives in the description, not
    // this guard. Host-only settings ignored by this family also do not block restoration.
    let mut renamed = (*model::known("NHM-5").unwrap()).clone();
    renamed.name = String::from("Renamed model label");
    *owner.model.lock().unwrap() = Arc::new(renamed);
    owner.settings.lock().unwrap().https_proxy = true;
    owner.settings.lock().unwrap().internet = true;
    *owner.number.lock().unwrap() = Some(String::from("345678"));
    drop(phone.restore_snapshot(&snapshot).unwrap());
    let after = stored(&phone);
    assert_ne!(after.1.sim, before.1.sim, "the current host number wins over the captured SIM file");
    phone.close();
}

#[test]
fn a_corrected_profile_still_opens_old_snapshots() {
    let temp = Temp::new("snapshot-profile-corrections");
    initial(&temp.0);
    let (phone, owner) = open(&temp.0);
    let memory = phone.take_snapshot().unwrap();
    let file = phone.save_snapshot().unwrap();
    // A correction of the profile's display or key data, or a new field of it, is not a new
    // phone: the older snapshot still opens, and the current profile shapes the restored run.
    let mut corrected = (*model::known("NHM-5").unwrap()).clone();
    if let crate::model::Board::Dct3(board) = &mut corrected.board {
        board.colours = [[[9; 3]; 2]; 2];
    }
    *owner.model.lock().unwrap() = Arc::new(corrected);
    drop(phone.restore_snapshot(&memory).unwrap());
    let listed = phone.snapshots().unwrap();
    assert!(listed.iter().filter(|s| s.id == file.id).all(|s| s.unavailable.is_none()));
    assert_eq!(phone.restore_snapshot_file(&file.id, false).unwrap(), RestoreOutcome::Resumed);
    phone.close();
}

#[test]
fn snapshot_settings_and_automatic_undo_restore_running_configuration() {
    let temp = Temp::new("snapshot-settings-undo");
    initial(&temp.0);
    let (phone, owner) = open(&temp.0);
    let memory = phone.take_snapshot().unwrap();
    let first = phone.save_snapshot().unwrap();
    {
        let mut settings = owner.settings.lock().unwrap();
        settings.fake_sim = false;
        settings.fake_network = true;
        settings.internet = true;
        settings.https_proxy = true;
    }
    *owner.number.lock().unwrap() = Some("345678".into());
    phone.restart();
    ready(&phone);
    let later = phone.take_snapshot().unwrap();
    assert_eq!(later.settings(), SnapshotSettings { fake_sim: false, fake_network: true });
    assert!(inspect(&phone, |p| p.machine.saved().1.sim.is_none()));
    phone.restore_snapshot_file(&first.id, false).unwrap();
    let restored = owner.settings.lock().unwrap().clone();
    assert!(restored.fake_sim && !restored.fake_network && restored.internet && restored.https_proxy);
    assert_eq!(*owner.number.lock().unwrap(), Some("345678".into()));
    assert_eq!(phone.take_snapshot().unwrap().settings(), memory.settings());
    assert!(inspect(&phone, |p| p.machine.saved().1.sim.is_some()));
    let disk = Settings::read(&temp.0).unwrap().unwrap();
    assert!(disk.fake_sim && !disk.fake_network);
    phone.restore_snapshot_file("automatic", false).unwrap();
    assert_eq!(phone.take_snapshot().unwrap().settings(), later.settings());
    assert!(inspect(&phone, |p| p.machine.saved().1.sim.is_none()));
    drop(phone.restore_snapshot(&memory).unwrap());
    assert_eq!(phone.take_snapshot().unwrap().settings(), memory.settings());
    assert!(!phone.status().needs_restart);
    phone.close();
    let disk = Settings::read(&temp.0).unwrap().unwrap();
    assert!(disk.fake_sim && !disk.fake_network);
}

/// A phone that a service shop left with its own Net Monitor byte, 0x03: a value that is neither
/// of Nemu's. Nobody chose anything in Nemu, so nothing is written, and the phone's own value shows.
#[test]
fn a_phone_with_the_service_monitor_byte_stays_as_it_is() {
    let temp = Temp::new("service-monitor-byte");
    // a journal as Dct3Machine::new makes it, with the monitor byte 0x03: on, as the service left it
    let board = nemu_family_dct3::Board::nhm5();
    let machine = nemu_family_dct3::Dct3Machine::new(board.clone(), &vec![0xFF; 2 << 20]);
    let mut flash = machine.flash();
    let journal = 0x1E_0000;
    let (record, size) = (journal + 0x20, 0x4800);
    let at = record + 6 + 0x57C;
    flash[at] = 0x03;
    let sum = flash[record + 6..record + 6 + size].iter().fold(0u8, |sum, &b| sum.wrapping_add(b));
    flash[record + 1] = sum;
    assert_eq!(nemu_family_dct3::net_monitor(&board, &flash), Some(true), "0x03 is on");
    initial(&temp.0);
    let storage = Storage::open(&temp.0).unwrap();
    storage.save(&flash, &Rest { rtc: [32, 0, 0, 0], sim: None }, SystemTime::now(), &[]).unwrap();
    drop(storage);
    let (phone, owner) = open(&temp.0);
    assert_eq!(phone.status().net_monitor, Some(true), "the phone's own value, on");
    assert!(owner.settings.lock().unwrap().net_monitor.is_none(), "nobody chose");
    assert_eq!(std::fs::read(temp.0.join("state/nor.bin")).unwrap(), flash, "nothing was written");
    assert!(!temp.0.join("state.before-flags").exists(), "no backup was kept");
    phone.close();
}

/// A choice whose backup does not come through leaves the phone as it was: nothing is written and
/// nothing is kept, and the phone's own value shows.
#[test]
fn a_failed_backup_leaves_the_switch_alone() {
    let temp = Temp::new("net-monitor-backup-fails");
    // a journal with the switch off, as a new phone keeps it, so the write would have a place
    let board = nemu_family_dct3::Board::nhm5();
    let machine = nemu_family_dct3::Dct3Machine::new(board.clone(), &vec![0xFF; 2 << 20]);
    let flash = machine.flash();
    assert_eq!(nemu_family_dct3::net_monitor(&board, &flash), Some(false), "a new phone's switch is off");
    let storage = Storage::open(&temp.0).unwrap();
    storage.save(&flash, &Rest { rtc: [32, 0, 0, 0], sim: None }, SystemTime::now(), &[]).unwrap();
    drop(storage);
    // the backup cannot go where it belongs: a file is in the way
    std::fs::write(temp.0.join("state.before-flags"), b"not a folder").unwrap();
    let first = open(&temp.0);
    let before = flash.clone();
    let mut choice = settings();
    choice.net_monitor = Some(true);
    *first.1.settings.lock().unwrap() = choice;
    drop(first.0);
    let (phone, _) = open(&temp.0);
    assert_eq!(phone.status().net_monitor, Some(false), "the phone's own value still shows");
    let after = std::fs::read(temp.0.join("state/nor.bin")).unwrap();
    assert_eq!(after, before, "the flash keeps what the phone holds: the write never came");
    assert!(!temp.0.join("state/before-flags").exists());
    assert!(!temp.0.join("state.copy").exists(), "the failed backup left nothing behind");
    phone.close();
}

/// A phone that runs is saved and left for a moment (Restart): the choice the user made while it
/// was Saving is applied before it starts again, without anyone turning it off first.
#[test]
fn a_restart_applies_a_changed_net_monitor_switch() {
    let temp = Temp::new("net-monitor-restart");
    // a journal with the switch off, as a new phone keeps it
    let board = nemu_family_dct3::Board::nhm5();
    let machine = nemu_family_dct3::Dct3Machine::new(board.clone(), &vec![0xFF; 2 << 20]);
    let flash = machine.flash();
    let storage = Storage::open(&temp.0).unwrap();
    storage.save(&flash, &Rest { rtc: [32, 0, 0, 0], sim: None }, SystemTime::now(), &[]).unwrap();
    drop(storage);
    let (phone, owner) = open(&temp.0);
    assert_eq!(phone.status().net_monitor, Some(false), "a new phone's switch is off");
    // the user turns it on while the phone is paused, then asks for a restart
    phone.pause(false);
    owner.settings.lock().unwrap().net_monitor = Some(true);
    phone.restart();
    ready(&phone);
    assert_eq!(phone.status().net_monitor, Some(true), "the restart applied the choice");
    let held = inspect(&phone, |p| p.machine.saved().0.to_vec());
    assert_eq!(nemu_family_dct3::net_monitor(&board, &held), Some(true), "the flash holds the switch");
    phone.close();
}

/// A phone whose journal no service menu has ever touched: the switch it holds is read and shown
/// at its start, so the banner can ask for a restart when the user chooses another value.
#[test]
fn a_new_phone_shows_the_switch_it_holds_at_its_first_start() {
    let temp = Temp::new("net-monitor-first-start");
    let model = model::known("NHM-5").unwrap();
    let board = nemu_family_dct3::Board::nhm5();
    let machine = nemu_family_dct3::Dct3Machine::new(board.clone(), &vec![0xFF; 2 << 20]);
    let flash = machine.flash();
    let storage = Storage::open(&temp.0).unwrap();
    storage.save(&flash, &Rest { rtc: [32, 0, 0, 0], sim: None }, SystemTime::now(), &[]).unwrap();
    drop(storage);
    let (phone, owner) = open(&temp.0);
    assert_eq!(phone.status().net_monitor, Some(false), "a new 3310's switch is off");
    assert!(owner.settings.lock().unwrap().net_monitor.is_none(), "nobody chose anything");
    // a choice that agrees with the phone asks for nothing; one that differs asks for a start
    owner.settings.lock().unwrap().net_monitor = Some(true);
    let chosen = owner.settings.lock().unwrap().clone();
    phone.compare(&chosen, Some(&model));
    assert!(phone.status().needs_restart, "the banner asks for a start");
    owner.settings.lock().unwrap().net_monitor = Some(false);
    let chosen = owner.settings.lock().unwrap().clone();
    phone.compare(&chosen, Some(&model));
    assert!(!phone.status().needs_restart, "the phone already holds what was chosen");
    phone.close();
}

/// A phone that nobody ever closed chose the Net Monitor before its first start: the banner asks
/// for a start until it has one, and the start applies the choice to the flash that the restart
/// saves, so the fresh phone runs with what was chosen, which is then nobody's wish any more.
#[test]
fn a_first_start_applies_a_net_monitor_chosen_beforehand() {
    let temp = Temp::new("net-monitor-first-start-choice");
    // the boot helper has no firmware, so a first start cannot be run from it
    let firmware = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/nhm5/files/noki3310");
    if !firmware.exists() { return println!("skipped: retail firmware not present"); }
    let model = model::known("NHM-5").unwrap();
    let mut choice = settings();
    choice.net_monitor = Some(true);
    let state = Arc::new(OwnerState {
        settings: Mutex::new(choice),
        model: Mutex::new(model.clone()),
        number: Mutex::new(None),
        firmware: Mutex::new(Some(firmware)),
    });
    let storage = Storage::open(&temp.0).unwrap();
    let phone = Phone::of(model.clone(), storage, Files::default(), Box::new(TestOwner(state.clone()))).unwrap();
    let owner = state;
    phone.start();
    ready(&phone);
    let chosen = owner.settings.lock().unwrap().clone();
    phone.compare(&chosen, Some(&model));
    assert!(phone.status().needs_restart, "the banner asks for a start");
    phone.pause(false);
    phone.restart();
    ready(&phone);
    assert_eq!(phone.status().net_monitor, Some(true), "the start applied the choice");
    assert!(owner.settings.lock().unwrap().net_monitor.is_none(), "the choice has gone");
    assert!(temp.0.join("state.before-flags").is_dir(), "the old flash was kept");
    phone.close();
}

#[test]
fn snapshot_settings_keep_concurrent_description_edits() {
    let temp = Temp::new("snapshot-settings-description");
    let phones = crate::Phones::new(&temp.0, None, None, crate::Legacy::default()).unwrap();
    let id = phones.add("NHM-5", None, None, "Original", "original-skin").unwrap();
    let folder = temp.0.join("phones").join(&id);
    initial(&folder);
    phones.change(&id, serde_json::json!({"fakeNetwork": false}).as_object().unwrap()).unwrap();
    let handle = phones.open(&id).unwrap();
    let phone = phones.phone(handle).unwrap();
    phone.start();
    ready(&phone);
    let snapshot = phone.take_snapshot().unwrap();
    std::thread::scope(|scope| {
        let restore = scope.spawn(|| drop(phone.restore_snapshot(&snapshot).unwrap()));
        let edit = scope.spawn(|| phones.change(&id, serde_json::json!({
            "name": "Current", "skin": "current-skin", "internet": true, "httpsProxy": true,
        }).as_object().unwrap()).unwrap());
        restore.join().unwrap();
        edit.join().unwrap();
    });
    let list = phones.list();
    assert_eq!(list[0]["name"], "Current");
    assert_eq!(list[0]["skin"], "current-skin");
    assert_eq!(list[0]["internet"], true);
    assert_eq!(list[0]["httpsProxy"], true);
    assert_eq!(list[0]["fakeSim"], true);
    assert_eq!(list[0]["fakeNetwork"], false);
    phones.close(handle, false).unwrap();
}

#[test]
fn host_snapshot_write_failures_keep_live_state_and_block_unsafe_saves() {
    for (point, blocks) in [("staged", false), ("new-moved", true), ("settings-written", true), ("settings-cleared", true)] {
        let temp = Temp::new(&format!("host-snapshot-error-{point}"));
        initial(&temp.0);
        let (phone, _) = open(&temp.0);
        let snapshot = phone.take_snapshot().unwrap();
        change(&phone);
        phone.save_state().unwrap();
        let before = stored(&phone);
        inspect(&phone, move |_| testing::fail_next(point));
        assert!(phone.restore_snapshot(&snapshot).is_err());
        let live = stored(&phone);
        assert!(live.0 == before.0);
        assert_eq!(live.1, before.1, "a failed write must never install the candidate");
        if blocks {
            phone.pause(false);
            let count = inspect(&phone, |phone| phone.machine.icount());
            assert_eq!(inspect(&phone, |phone| phone.machine.icount()), count);
            assert_eq!(phone.status().state, State::Paused);
            assert!(phone.save_state().is_err(), "queued saves cannot replace the uncertain disk generation");
        }
        phone.close();
        let storage = Storage::open(&temp.0).unwrap();
        let saved = storage.load().unwrap().unwrap();
        if !blocks {
            assert!(saved.flash == before.0);
            assert_eq!(saved.rest, before.1);
        }
        assert!(!temp.0.join("state.new").exists() && !temp.0.join("state.old").exists());
    }
}

#[test]
fn host_snapshot_stops_recording_normally_only_after_success() {
    #[derive(Debug, PartialEq)]
    struct Recorded {
        pictures: Vec<(u64, Vec<u8>)>,
        sound: Vec<(u64, Vec<i16>)>,
    }
    fn drain(recording: &mut Recording) -> Recorded {
        let ([width, height], _) = recording.shape();
        let mut pixels = vec![0; width * height * 3];
        let mut pictures = Vec::new();
        while let Some((at, count)) = recording.take(&mut pixels) {
            pictures.push((at, pixels[..count].to_vec()));
        }
        let mut samples = [0; 9600];
        let mut sound = Vec::new();
        while let Some((at, count)) = recording.listen(&mut samples) {
            sound.push((at, samples[..count].to_vec()));
        }
        assert!(!recording.more(), "everything needed to finish the video remains drainable");
        Recorded { pictures, sound }
    }
    let temp = Temp::new("host-snapshot-recording");
    initial(&temp.0);
    let (phone, _) = open(&temp.0);
    let snapshot = phone.take_snapshot().unwrap();
    phone.record(true);
    phone.pause(false);
    let until = Instant::now() + PATIENCE;
    let mut seen = 0;
    while phone.status().recording == 0 {
        assert!(Instant::now() < until, "the ordinary recording path starts");
        seen = phone.wait_for_change(seen, Duration::from_millis(100)).unwrap();
    }
    phone.pause(true);
    inspect(&phone, |_| ());
    let mut normal_stop = phone.recording().clone();
    normal_stop.end(None);
    for point in ["staged", "new-moved"] {
        inspect(&phone, move |_| testing::fail_next(point));
        assert!(phone.restore_snapshot(&snapshot).is_err());
        assert!(phone.recording().runs(), "a failed restore must not stop or truncate recording");
        assert!(phone.status().recording > 0);
    }
    drop(phone.restore_snapshot(&snapshot).unwrap());
    assert_eq!(phone.status().recording, 0, "the frontend hears that recording ended");
    let mut actual = phone.recording();
    assert!(!actual.runs());
    assert_eq!(actual.ended(), Some(None), "normal stop, not an encoding failure");
    assert_eq!(actual.shape(), normal_stop.shape());
    let expected = drain(&mut normal_stop);
    assert!(!expected.pictures.is_empty() && !expected.sound.is_empty());
    assert_eq!(drain(&mut actual), expected, "identical frames and PCM to the normal Stop action");
    drop(actual);
    phone.close();
}

#[test]
fn host_snapshot_closed_phone_returns_not_running() {
    let temp = Temp::new("host-snapshot-not-running");
    let model = model::known("RM-561").unwrap();
    let storage = Storage::open(&temp.0).unwrap();
    let state = Arc::new(OwnerState { settings: Mutex::new(settings()), model: Mutex::new(model.clone()), number: Mutex::new(None), firmware: Mutex::new(None) });
    let phone = Phone::of(model, storage, Files::default(), Box::new(TestOwner(state))).unwrap();
    phone.close();
    assert!(phone.take_snapshot().err().unwrap().contains("not running"));
}

/// The folder with the newest firmware for the 2700, as the app's owner has it.
pub(in crate::phone) fn rm561_firmware() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/rm561/files")
}

/// The same for the 5130.
fn rm495_firmware() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/rm495/files")
}

fn rm303_firmware() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/rm303/files")
}

fn rm217_firmware() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/rm217/files")
}

fn open_rm561(folder: &Path) -> (Phone, Arc<OwnerState>) {
    open_new("RM-561", rm561_firmware(), folder)
}

/// A phone with real firmware, ready to take captures. The folder holds no saved flash,
/// as a phone that nobody ever closed: a snapshot must work anyway, right from its boot.
pub(in crate::phone) fn open_new(code: &str, firmware: PathBuf, folder: &Path) -> (Phone, Arc<OwnerState>) {
    let model = model::known(code).unwrap();
    let state = Arc::new(OwnerState {
        settings: Mutex::new(Settings::read(folder).unwrap().unwrap_or_else(settings)),
        model: Mutex::new(model.clone()),
        number: Mutex::new(None),
        firmware: Mutex::new(Some(firmware)),
    });
    let storage = Storage::open(folder).unwrap();
    let phone = Phone::of(model, storage, Files::default(), Box::new(TestOwner(state.clone()))).unwrap();
    phone.start();
    (phone, state)
}

/// Until the phone has started, and then it stands still.
fn started(phone: &Phone) {
    let (until, mut seen) = (Instant::now() + 5 * PATIENCE, 0);
    while !phone.status().state.awake() {
        assert!(Instant::now() < until, "the 2700 starts: {:?}", phone.status());
        seen = phone.wait_for_change(seen, Duration::from_millis(100)).unwrap();
    }
    phone.pause(true);
    inspect(phone, |_| ());
}

#[test]
fn rap_snapshot_file_round_trip_in_a_new_process() {
    round_trip("RM-561", rm561_firmware());
}

/// A file does not have the board, so a phone that is not a 2700 shows that it comes from the host.
#[test]
fn the_5130_snapshot_file_round_trip_in_a_new_process() {
    round_trip("RM-495", rm495_firmware());
}

#[test]
#[ignore = "needs the firmware files"]
fn the_5310_snapshot_file_round_trip_in_a_new_process() {
    round_trip("RM-303", rm303_firmware());
}

#[test]
#[ignore = "needs the firmware files"]
fn the_6300_snapshot_file_round_trip_in_a_new_process() {
    round_trip("RM-217", rm217_firmware());
}

fn round_trip(model: &str, firmware: PathBuf) {
    if !firmware.exists() { return println!("skipped: retail firmware not present"); }
    let temp = Temp::new(&format!("rap-snapshot-process-{model}"));
    for stage in ["save", "restore", "list"] {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "phone::snapshot::tests::rap_snapshot_file_process_child", "--nocapture"])
            .env("NEMU_SNAPSHOT_MODEL", model).env("NEMU_SNAPSHOT_FIRMWARE", &firmware)
            .env("NEMU_SNAPSHOT_FILE_DIR", &temp.0).env("NEMU_SNAPSHOT_FILE_STAGE", stage).status().unwrap();
        assert_eq!(status.code(), Some(0), "{stage}");
    }
}

#[test]
fn rap_snapshot_file_process_child() {
    let Some(folder) = std::env::var_os("NEMU_SNAPSHOT_FILE_DIR") else { return };
    let folder = PathBuf::from(folder);
    let (phone, _) = open_new(&std::env::var("NEMU_SNAPSHOT_MODEL").unwrap(), std::env::var_os("NEMU_SNAPSHOT_FIRMWARE").unwrap().into(), &folder);
    if std::env::var("NEMU_SNAPSHOT_FILE_STAGE").unwrap() == "save" {
        started(&phone);
        let before = stored(&phone);
        let expected = inspect(&phone, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap());
        std::fs::write(folder.join("expected-machine"), expected).unwrap();
        std::fs::write(folder.join("expected-flash"), &before.0).unwrap();
        let start = Instant::now();
        let saved = phone.save_snapshot().unwrap();
        eprintln!("rap snapshot file: {} bytes, save {:.3} ms", saved.bytes, start.elapsed().as_secs_f64() * 1000.0);
        assert!(saved.bytes < 2 << 20, "a first-boot diff stays small, not {}", saved.bytes);
        std::fs::write(folder.join("capture-id"), saved.id).unwrap();
        return;
    }
    if std::env::var("NEMU_SNAPSHOT_FILE_STAGE").unwrap() == "list" {
        started(&phone);
        let saved = phone.save_snapshot().unwrap();
        for n in 0..49 { std::fs::copy(folder.join(format!("snapshots/{}.snap", saved.id)),
            folder.join(format!("snapshots/{n:016x}-{}.snap", &saved.id[17..]))).unwrap(); }
        let start = Instant::now();
        let list = phone.snapshots().unwrap();
        eprintln!("rap snapshot list of {}: {:.3} ms", list.len(), start.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(list.len(), 51);
        assert!(list.iter().all(|s| s.unavailable.is_none()));
        return;
    }
    started(&phone);
    let id = std::fs::read_to_string(folder.join("capture-id")).unwrap();
    let start = Instant::now();
    assert_eq!(phone.restore_snapshot_file(&id, false).unwrap(), RestoreOutcome::Resumed);
    eprintln!("rap snapshot file: restore with durable undo {:.3} ms", start.elapsed().as_secs_f64() * 1000.0);
    let restored = inspect(&phone, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap());
    let expected = std::fs::read(folder.join("expected-machine")).unwrap();
    if restored != expected {
        let n = restored.iter().zip(&expected).position(|(a, b)| a != b).unwrap_or(0);
        panic!("guest state differs at {n}: restored {}, expected {}",
            String::from_utf8_lossy(&restored[n.saturating_sub(80)..(n+80).min(restored.len())]),
            String::from_utf8_lossy(&expected[n.saturating_sub(80)..(n+80).min(expected.len())]));
    }
    assert!(stored(&phone).0 == std::fs::read(folder.join("expected-flash")).unwrap());
    let list = phone.snapshots().unwrap();
    assert_eq!(list.len(), 2);
    assert!(list[0].automatic && !list[1].automatic);
    assert!(list.iter().all(|s| s.unavailable.is_none() && !s.picture.is_empty()));
    phone.pause(false);
    let until = Instant::now() + PATIENCE;
    let count = inspect(&phone, |p| p.machine.icount());
    while inspect(&phone, |p| p.machine.icount()) == count {
        assert!(Instant::now() < until, "the restored 2700 runs on");
        std::thread::yield_now();
    }
    assert!(phone.status().state.awake());
    phone.pause(true);
    inspect(&phone, |_| ());
    phone.delete_snapshot(&id).unwrap();
    assert!(phone.snapshots().unwrap().iter().all(|s| s.id != id));
    assert_eq!(phone.delete_snapshot("../phone.txt"), Err(SnapshotError::InvalidId));
}

/// The internet and the stations of the radio are the user's, and not the phone's of that moment.
#[test]
fn a_restored_2700_has_the_internet_and_the_stations_of_now() {
    if !rm561_firmware().exists() { return println!("skipped: retail firmware not present"); }
    let temp = Temp::new("rap-snapshot-internet");
    let (phone, owner) = open_rm561(&temp.0);
    started(&phone);
    inspect(&phone, |p| p.machine.rap_mut().unwrap().set_stations(vec![]));
    let snapshot = phone.take_snapshot().unwrap();
    let state = |phone: &Phone| inspect(phone, |p| {
        let machine = serde_json::to_string(&p.snapshot().unwrap()).unwrap();
        (p.internet().is_on(), machine.contains(r#""khz":88700"#))
    });
    assert_eq!(state(&phone), (false, false));
    for on in [true, false] {
        owner.settings.lock().unwrap().internet = on;
        drop(phone.restore_snapshot(&snapshot).unwrap());
        assert_eq!(state(&phone), (on, true));
        assert!(!phone.status().needs_restart);
    }
    // another Bluetooth chip needs a start
    owner.settings.lock().unwrap().adapter = Some("1-1".into());
    drop(phone.restore_snapshot(&snapshot).unwrap());
    assert!(phone.status().needs_restart);
    phone.close();
}

/// The first boot's flash of the 9.98 firmware, as `flash_base` will make it.
fn rm561_base() -> Option<std::sync::Arc<[u8]>> {
    if !rm561_firmware().exists() { return None }
    let model = model::known("RM-561").unwrap();
    let files = crate::firmware::newest_in(&rm561_firmware(), &model).unwrap();
    let Board::Rap(board) = &model.board else { unreachable!() };
    Some(crate::machine::first_flash(&board, &files).unwrap())
}

#[test]
fn rap_first_flash_digest_of_the_9_98_firmware_is_pinned() {
    use sha2::{Digest, Sha256};
    // The blocks of every 2700 capture are differenced against this flash, and its digest
    // names the base inside the file. A change to it — another firmware order, another
    // nor_from_fpsx — makes every old capture of every 2700 undecodable as "needs the
    // firmware it was made with", so a change here is a compatibility break to weigh.
    let Some(base) = rm561_base() else { return println!("skipped: retail firmware not present") };
    assert_eq!(Sha256::digest(&base[..]).as_slice(), hex("52f8908b466745a55536bd2b27e2f3382ce8b92bb1a515fe6b88c5672784324c"));
}

/// 32 bytes from 64 hex digits.
fn hex(text: &str) -> [u8; 32] {
    let bytes = (0..32).map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap()).collect::<Vec<_>>();
    bytes.try_into().unwrap()
}

/// The folder of the 9.95 firmware, if it is there: another base for a capture to refuse.
fn rm561_995() -> Option<std::path::PathBuf> {
    let folder = rm561_firmware().parent().unwrap().join("9.95-0590823");
    folder.is_dir().then_some(folder)
}

/// A 2700 that runs another firmware than `open_rm561` gives, so a capture made with the
/// other base is not one it can open.
fn open_rm561_995(folder: &Path) -> (Phone, Arc<OwnerState>) {
    let model = model::known("RM-561").unwrap();
    let state = Arc::new(OwnerState {
        settings: Mutex::new(Settings::read(folder).unwrap().unwrap_or_else(settings)),
        model: Mutex::new(model.clone()),
        number: Mutex::new(None),
        firmware: Mutex::new(Some(rm561_995().unwrap())),
    });
    let storage = Storage::open(folder).unwrap();
    let phone = Phone::of(model, storage, Files::default(), Box::new(TestOwner(state.clone()))).unwrap();
    phone.start();
    (phone, state)
}

#[test]
fn rap_snapshot_files_refuse_another_firmware_base_and_damage_without_changes() {
    if !rm561_firmware().exists() { return println!("skipped: retail firmware not present"); }
    let Some(_995) = rm561_995() else { return println!("skipped: second firmware not present") };
    let temp = Temp::new("rap-snapshot-refuse");
    let (phone, _) = open_rm561(&temp.0);
    started(&phone);
    let saved = phone.save_snapshot().unwrap();
    let path = temp.0.join("snapshots").join(format!("{}.snap", saved.id));
    let original = std::fs::read(&path).unwrap();
    // One folder holds one phone; look at the capture of the same phone through others.
    phone.close();

    // Another firmware: the digest of the base names a flash that the 9.95 one is not, so
    // the same folder with the same identity under that firmware cannot open the capture.
    let (other, _) = open_rm561_995(&temp.0);
    started(&other);
    assert_eq!(other.restore_snapshot_file(&saved.id, false), Err(SnapshotError::NeedsFirmware));
    // Listing reads only the header, so the file looks normal until it is opened, and the
    // refused restore changed nothing.
    let before = inspect(&other, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap());
    let listed = other.snapshots().unwrap().into_iter().find(|s| s.id == saved.id).unwrap();
    assert_eq!(listed.unavailable, None);
    assert_eq!(inspect(&other, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap()), before);
    assert!(!temp.0.join("snapshots/automatic.snap").exists());
    other.close();

    // Under the firmware the capture was made with, damage is damage.
    let (phone, _) = open_rm561(&temp.0);
    started(&phone);
    let before = inspect(&phone, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap());
    let disk = std::fs::read(temp.0.join("state/nor.bin")).ok();
    for variant in ["truncated", "flipped"] {
        let mut bytes = original.clone();
        if variant == "truncated" { bytes.truncate(bytes.len() / 2); }
        else { let n = bytes.len() / 2; bytes[n] ^= 1; }
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(phone.restore_snapshot_file(&saved.id, false), Err(SnapshotError::Damaged), "{variant}");
        let listed = phone.snapshots().unwrap().into_iter().find(|s| s.id == saved.id).unwrap();
        // Listing reads the header, the picture and the table, so a cut that far in shows
        // while a flipped byte inside a section waits for the open.
        if variant == "flipped" { assert_eq!(listed.unavailable, None); }
        else { assert_eq!(listed.unavailable, Some(SnapshotError::Damaged)); }
        assert_eq!(inspect(&phone, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap()), before);
        assert_eq!(std::fs::read(temp.0.join("state/nor.bin")).ok(), disk);
        assert!(!temp.0.join("snapshots/automatic.snap").exists());
    }
    std::fs::write(&path, &original).unwrap();
    assert_eq!(phone.restore_snapshot_file(&saved.id, false), Ok(RestoreOutcome::Resumed),
        "the capture is whole again");
    phone.close();
}

#[test]
fn rap_snapshot_restore_puts_the_memory_card_back_in() {
    if !rm561_firmware().exists() { return println!("skipped: retail firmware not present") };
    let temp = Temp::new("rap-snapshot-card");
    let (phone, _) = open_rm561(&temp.0);
    started(&phone);
    // The card is part of the phone, not of the capture: while it is saved, the phone runs
    // as if the card had been taken out for a moment.
    phone.insert_card(true);
    phone.pause(false);
    let (until, mut seen) = (Instant::now() + 5 * PATIENCE, 0);
    while !phone.status().card {
        assert!(Instant::now() < until, "the card is in: {:?}", phone.status().card_error);
        seen = phone.wait_for_change(seen, Duration::from_millis(100)).unwrap();
    }
    phone.pause(true);
    inspect(&phone, |_| ());
    let saved = phone.save_snapshot().unwrap();
    phone.pause(false);
    assert_eq!(phone.restore_snapshot_file(&saved.id, false), Ok(RestoreOutcome::Resumed));
    // The runner gives the phone the moment without a card on the guest's clock, then puts
    // it back while the phone is running.
    let (until, mut seen) = (Instant::now() + 5 * PATIENCE, 0);
    while !phone.status().card || !phone.status().state.awake() {
        assert!(Instant::now() < until, "the restored 2700 has its card back: {:?}", phone.status());
        seen = phone.wait_for_change(seen, Duration::from_millis(100)).unwrap();
    }
    assert!(phone.status().card, "the card is back in");
    phone.close();
}

#[test]
fn rap_snapshot_go_back_can_be_undone_to_the_later_phone() {
    if !rm561_firmware().exists() { return println!("skipped: retail firmware not present") };
    let temp = Temp::new("rap-snapshot-undo");
    let (phone, _) = open_rm561(&temp.0);
    started(&phone);
    let saved = phone.save_snapshot().unwrap();
    assert!(!saved.picture.is_empty(), "the picture of the list comes from the running phone");
    // Walk the menus until the display no longer shows what the capture kept.
    phone.pause(false);
    let mut presses = 0;
    let (walk_until, mut seen) = (Instant::now() + 5 * PATIENCE, 0);
    let mut later = Vec::new();
    for _ in 0..40 {
        phone.key(Key::Down, true);
        phone.key(Key::Down, false);
        presses += 1;
        seen = phone.wait_for_change(seen, Duration::from_secs(5)).unwrap();
        if !phone.frame().pixels.is_empty() && phone.frame().pixels != saved.picture {
            later = phone.frame().pixels.clone();
            break;
        }
        assert!(Instant::now() < walk_until, "the menus were walked: {} presses", presses);
    }
    assert!(!later.is_empty(), "the phone shows another screen after {} presses", presses);
    assert_ne!(later, saved.picture);
    phone.pause(true);
    inspect(&phone, |_| ());

    // Going back shows what the capture kept again.
    assert_eq!(phone.restore_snapshot_file(&saved.id, false), Ok(RestoreOutcome::Resumed));
    assert!(phone.frame().pixels == saved.picture, "the display is the one that was captured");
    // What was on the phone when it went back was kept as the automatic capture: restoring
    // that undoes the trip.
    let undo = phone.snapshots().unwrap().into_iter().find(|s| s.automatic).unwrap();
    assert_eq!(phone.restore_snapshot_file(&undo.id, true), Ok(RestoreOutcome::Resumed));
    phone.pause(false);
    let (until, mut seen) = (Instant::now() + 5 * PATIENCE, 0);
    while phone.frame().pixels != later {
        assert!(Instant::now() < until, "the undone 2700 shows the later screen");
        seen = phone.wait_for_change(seen, Duration::from_millis(100)).unwrap();
    }
    phone.close();
}

#[test]
fn host_snapshot_restores_right_after_a_start_while_it_boots() {
    let temp = Temp::new("host-snapshot-restore-after-start");
    initial(&temp.0);
    // What the saved moment is: the machine and the flash as they stand then.
    let (saved, expected, flash) = {
        let (phone, _) = open(&temp.0); // ready: booted and paused
        let saved = phone.save_snapshot().unwrap();
        let expected = inspect(&phone, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap());
        let flash = stored(&phone).0;
        change(&phone);
        phone.save_state().unwrap();
        phone.close();
        (saved, expected, flash)
    };
    // A reopened phone: the Restore order is sent right after Start, while it still boots.
    let (phone, _) = boot(&temp.0);
    assert_eq!(phone.restore_snapshot_file(&saved.id, false).unwrap(), RestoreOutcome::Resumed);
    // Not only did it answer: the phone is the saved moment again. It runs on the moment it is
    // restored, so the counters of how far it has come move; everything else must be the saved moment.
    phone.pause(true);
    inspect(&phone, |_| ());
    let restored = serde_json::from_slice::<serde_json::Value>(&inspect(&phone, |p| serde_json::to_vec(&p.snapshot().unwrap()).unwrap())).unwrap();
    let expected = serde_json::from_slice::<serde_json::Value>(&expected).unwrap();
    // What moving with time is not compared: the counters of how far the phone has come.
    const MOVES: &[&str] = &["core.cpu.data.icount", "core.cpu.data.limit", "core.cpu.data.poll_at",
        "core.hardware.data.mad2.data.ccont.data.now", "core.hardware.data.mad2.data.polled"];
    fn walk(a: &serde_json::Value, b: &serde_json::Value, prefix: &str, out: &mut Vec<String>) {
        match (a, b) {
            (serde_json::Value::Object(x), serde_json::Value::Object(y)) => {
                for (k, v) in x {
                    let path = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                    if MOVES.contains(&path.as_str()) { continue; }
                    match y.get(k) {
                        Some(w) => walk(v, w, &path, out),
                        None => out.push(format!("{path}: only in the restored phone")),
                    }
                }
            }
            _ => if a != b { out.push(format!("{prefix}: {a} != {b}")); },
        }
    }
    let mut diff = Vec::new();
    walk(&restored, &expected, "", &mut diff);
    assert!(diff.is_empty(), "the phone runs the saved moment: {}", diff.join("; "));
    assert_eq!(stored(&phone).0, flash, "the flash storage is the saved moment");
    // The saved moment was paused; the restored phone goes on from there.
    phone.pause(false);
    let count = inspect(&phone, |p| p.machine.icount());
    let until = Instant::now() + PATIENCE;
    while inspect(&phone, |p| p.machine.icount()) == count {
        assert!(Instant::now() < until, "the restored phone runs on");
        std::thread::yield_now();
    }
    assert!(phone.status().state.awake(), "the restored phone reaches its running state");
    phone.close();
}

/// The firmware of the 3410, 3330 or 8210, one .fls with the program and its language pack.
fn dct3_firmware(model: &str) -> PathBuf {
    let file = match model {
        "NHM-6" => "nhm6/files/3330.fls",
        "NSM-3" => "nsm3/files/8210_5.31ppm_c.fls",
        _ => "nhm2/files/3410_5-06c.fls",
    };
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware").join(file)
}

/// The host knows the 3410, the 3330 and the 8210: the file is one whole firmware, and a phone of it starts, comes to its
/// home screen, answers a key, and a save brings it back. The later stages read the folder that
/// the earlier ones left, so each runs whole in its own process.
fn comes_home_answers_a_key_and_starts_again(model: &str) {
    if !dct3_firmware(model).exists() {
        return eprintln!("skipped: no {}", dct3_firmware(model).display());
    }
    let temp = Temp::new(&format!("{model}-host"));
    for stage in 0..2 {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "phone::snapshot::tests::dct3_child", "--nocapture"])
            .env("NEMU_DCT3_MODEL", model).env("NEMU_DCT3_DIR", &temp.0).env("NEMU_DCT3_STAGE", stage.to_string()).status().unwrap();
        assert_eq!(status.code(), Some(0), "stage {stage}");
    }
}

#[test]
fn the_3410_comes_home_answers_a_key_and_starts_again() {
    comes_home_answers_a_key_and_starts_again("NHM-2");
}

#[test]
fn the_3330_comes_home_answers_a_key_and_starts_again() {
    comes_home_answers_a_key_and_starts_again("NHM-6");
}

#[test]
fn the_8210_comes_home_answers_a_key_and_starts_again() {
    comes_home_answers_a_key_and_starts_again("NSM-3");
}

#[test]
fn a_restored_3410_has_the_internet_of_now_and_its_own_page() {
    if !dct3_firmware("NHM-2").exists() { return println!("skipped: retail firmware not present"); }
    let temp = Temp::new("dct3-snapshot-internet");
    let model = model::known("NHM-2").unwrap();
    let state = Arc::new(OwnerState {
        settings: Mutex::new(settings()), model: Mutex::new(model.clone()), number: Mutex::new(None),
        firmware: Mutex::new(Some(dct3_firmware("NHM-2").parent().unwrap().to_path_buf())),
    });
    let phone = Phone::of(model, Storage::open(&temp.0).unwrap(), Files::default(), Box::new(TestOwner(state.clone()))).unwrap();
    phone.start();
    started(&phone);
    let snapshot = phone.take_snapshot().unwrap();
    state.settings.lock().unwrap().internet = true;
    drop(phone.restore_snapshot(&snapshot).unwrap());
    assert_eq!(inspect(&phone, |p| (p.internet().is_on(), p.internet().code().to_owned())), (true, "NHM-2".into()));
    phone.close();
}

/// One round of the tests above, in its own process. Stage 0 starts the new phone; stage 1 the one
/// the last round left behind.
#[test]
fn dct3_child() {
    let (Some(folder), Some(stage)) = (std::env::var_os("NEMU_DCT3_DIR"), std::env::var("NEMU_DCT3_STAGE").ok()) else { return };
    let folder = PathBuf::from(folder);
    let code = std::env::var("NEMU_DCT3_MODEL").unwrap();
    let model = model::known(&code).unwrap();
    let state = Arc::new(OwnerState {
        settings: Mutex::new(Settings::read(&folder).unwrap().unwrap_or_else(settings)),
        model: Mutex::new(model.clone()), number: Mutex::new(None),
        firmware: Mutex::new(Some(dct3_firmware(&code).parent().unwrap().to_path_buf())),
    });
    let storage = Storage::open(&folder).unwrap();
    let phone = Phone::of(model, storage, Files::default(), Box::new(TestOwner(state))).unwrap();
    phone.start();
    // The home screen offers Menu, and it stays when nothing changes.
    let until = Instant::now() + 5 * PATIENCE;
    let (mut seen, mut home) = (String::new(), false);
    let banner = "███▄███ ▄█▀█▄ ██▀█▄ ██ ██"; // Menu, as the phone draws it
    while !home {
        assert!(Instant::now() < until, "the {code} comes around: {:?}\n{seen}", phone.status());
        std::thread::sleep(Duration::from_millis(500));
        let screen = inspect(&phone, |phone| {
            let AnyMachine::Dct3(machine) = &mut phone.machine else { unreachable!("of this family") };
            machine.lcd().to_string()
        });
        home = screen.contains(banner) && screen == seen;
        seen = screen;
    }
    // The keys work: Menu opens.
    let screen = || inspect(&phone, |phone| {
        let AnyMachine::Dct3(machine) = &mut phone.machine else { unreachable!("of this family") };
        machine.lcd().to_string()
    });
    let menu = if code == "NHM-6" { Key::Menu } else { Key::SoftLeft };
    phone.key(menu, true);
    phone.key(menu, false);
    let until = Instant::now() + 5 * PATIENCE;
    while screen().contains(banner) {
        assert!(Instant::now() < until, "a key works");
        std::thread::sleep(Duration::from_millis(100));
    }
    phone.pause(true);
    // What a save leaves comes back whole.
    let before = stored(&phone).0;
    let saved = phone.save_snapshot().unwrap();
    assert_eq!(phone.restore_snapshot_file(&saved.id, false).unwrap(), RestoreOutcome::Resumed);
    assert!(stored(&phone).0 == before, "what is restored is what was saved");
    phone.save_state().unwrap();
    phone.close();
}

/// A snapshot holds the phone, not the private key that belongs to its folder.
#[test]
fn a_snapshot_has_no_private_key() {
    use crate::certificates::KEY_FILE;

    let temp = Temp::new("snapshot-key");
    initial(&temp.0);
    crate::certificates::make(&temp.0).unwrap();
    let key = std::fs::read(temp.0.join(KEY_FILE)).unwrap();
    let (phone, _) = open(&temp.0);
    let saved = phone.save_snapshot().unwrap();
    let file = std::fs::read(temp.0.join(files::DIRECTORY).join(format!("{}.snap", saved.id))).unwrap();
    assert!(!file.windows(key.len()).any(|w| w == key), "the key is not in the snapshot");
    phone.close();
}

/// Opening a phone that wants secure pages does not wait for the key that they need.
#[test]
fn opening_does_not_wait_for_the_key() {
    use crate::certificates::{KEY_FILE, SLOW};
    use std::sync::atomic::Ordering;

    let temp = Temp::new("https-key-slow");
    let model = model::known("RM-561").unwrap();
    let state = Arc::new(OwnerState {
        settings: Mutex::new(settings()), model: Mutex::new(model.clone()), number: Mutex::new(None), firmware: Mutex::new(None),
    });
    state.settings.lock().unwrap().https_proxy = true;
    let storage = Storage::open(&temp.0).unwrap();

    SLOW.store(true, Ordering::Relaxed);
    let start = Instant::now();
    let phone = Phone::of(model, storage, Files::default(), Box::new(TestOwner(state))).unwrap();
    let opened = start.elapsed();
    SLOW.store(false, Ordering::Relaxed);

    assert!(opened < Duration::from_millis(500), "opening waited {opened:?} for the key");
    assert!(!temp.0.join(KEY_FILE).exists(), "the key is still being made");

    let until = Instant::now() + PATIENCE;
    while !temp.0.join(KEY_FILE).exists() {
        assert!(Instant::now() < until, "the key is made in the background");
        std::thread::sleep(Duration::from_millis(20));
    }
    phone.close();
}

/// A start with the secure-pages switch on puts our root in, in place of an older one of ours.
#[test]
fn a_start_puts_our_root_in_place_of_an_old_one() {
    use crate::certificates::{Authority, KEY_FILE, NAME};

    if !rm561_firmware().exists() { return println!("skipped: retail firmware not present"); }
    let temp = Temp::new("https-root");

    // One start of the real firmware makes the phone's certificate store.
    let (phone, _) = open_rm561(&temp.0);
    let until = Instant::now() + 5 * PATIENCE;
    while !phone.status().state.awake() {
        assert!(Instant::now() < until, "the 2700 starts: {:?}", phone.status());
        std::thread::sleep(Duration::from_millis(50));
    }
    phone.save_state().unwrap();
    phone.close();

    // The switch was off for that start, so our root is not in the phone yet.
    crate::certificates::make(&temp.0).unwrap();
    let none = Authority::load(&temp.0).unwrap().unwrap();
    let none_certificate = none.certificate();
    let none_record = none.record().unwrap();
    let storage = Storage::open(&temp.0).unwrap();
    let mut saved = storage.load().unwrap().unwrap();
    let mut without: std::sync::Arc<[u8]> = saved.flash.clone().into();
    assert_eq!(
        nemu_firmware::add_authority(&mut without, NAME, &none_certificate, &none_record),
        Some(true),
        "with the switch off, no root was added",
    );

    // Put an older root of ours in, as a duplicate or a snapshot from another device would.
    let old_folder = temp.0.join("old");
    std::fs::create_dir_all(&old_folder).unwrap();
    crate::certificates::make(&old_folder).unwrap();
    let old = Authority::load(&old_folder).unwrap().unwrap();
    let old_certificate = old.certificate();
    let old_record = old.record().unwrap();
    let mut flash: std::sync::Arc<[u8]> = saved.flash.clone().into();
    assert_eq!(nemu_firmware::add_authority(&mut flash, NAME, &old_certificate, &old_record), Some(true));
    saved.flash = flash.to_vec();
    storage.save(&saved.flash, &saved.rest, saved.at, &[]).unwrap();
    drop(storage);

    // A start with the switch on replaces it with the root of this phone's own key.
    let model = model::known("RM-561").unwrap();
    let state = Arc::new(OwnerState {
        settings: Mutex::new(settings()), model: Mutex::new(model.clone()), number: Mutex::new(None), firmware: Mutex::new(None),
    });
    state.settings.lock().unwrap().https_proxy = true;
    let storage = Storage::open(&temp.0).unwrap();
    let phone = Phone::of(model, storage, Files::default(), Box::new(TestOwner(state))).unwrap();
    phone.start();
    let until = Instant::now() + 5 * PATIENCE;
    while !phone.status().state.awake() {
        assert!(Instant::now() < until, "the 2700 starts again: {:?}", phone.status());
        std::thread::sleep(Duration::from_millis(50));
    }
    phone.close();

    let new = Authority::load(&temp.0).unwrap().unwrap();
    let new_certificate = new.certificate();
    let new_record = new.record().unwrap();
    let flash = Storage::open(&temp.0).unwrap().load().unwrap().unwrap().flash;
    let mut after: std::sync::Arc<[u8]> = flash.clone().into();
    assert_eq!(nemu_firmware::add_authority(&mut after, NAME, &new_certificate, &new_record), Some(false), "the new root is in the phone");
    let mut old_copy: std::sync::Arc<[u8]> = flash.clone().into();
    assert_eq!(nemu_firmware::add_authority(&mut old_copy, NAME, &old_certificate, &old_record), Some(true), "the old root is gone");
    assert!(temp.0.join(KEY_FILE).exists(), "the key is in the phone's folder");
}

/// Each of these switches, and how the settings look with it the other way.
fn switched(change: impl Fn(&mut Settings)) -> Settings {
    let mut all = settings();
    change(&mut all);
    all
}

#[test]
fn only_what_the_phone_itself_reads_asks_for_a_start() {
    let temp = Temp::new("live-settings");
    initial(&temp.0);
    let (phone, _) = open(&temp.0);
    let model = model::known("NHM-5").unwrap();
    let compare = |settings: &Settings| {
        phone.compare(settings, Some(&model));
        (phone.status().needs_restart, phone.take_snapshot().unwrap().settings().fake_network, inspect(&phone, |p| (p.machine.has_network(), p.internet().is_on())))
    };
    assert_eq!(compare(&settings()), (false, false, (false, false)));
    assert_eq!(compare(&switched(|s| s.fake_network = true)), (false, true, (true, false)));
    assert_eq!(compare(&switched(|s| s.internet = true)), (false, false, (false, true)));
    assert_eq!(compare(&switched(|s| s.simplify_pages = true)), (false, false, (false, false)));
    for needs in [
        switched(|s| s.fake_sim = false), switched(|s| s.https_proxy = true), switched(|s| s.adapter = Some("1-1".into())),
        switched(|s| s.net_monitor = Some(true)), switched(|s| s.identity = crate::storage::new_identity().unwrap()),
    ] {
        assert!(compare(&needs).0, "{needs:?}");
        // the rest still counts at once, and the banner goes when it is taken back
        assert_eq!(compare(&Settings { internet: true, ..needs }), (true, false, (false, true)));
        assert_eq!(compare(&settings()), (false, false, (false, false)));
    }
    // Fast ones: the last one counts, also for a snapshot that was asked for right after it.
    for last in [true, false] {
        for on in [last, !last, last, !last, last] {
            phone.compare(&switched(|s| (s.fake_network, s.internet) = (on, on)), Some(&model));
        }
        assert_eq!(phone.take_snapshot().unwrap().settings().fake_network, last);
        assert_eq!(inspect(&phone, |p| (p.machine.has_network(), p.internet().is_on())), (last, last));
        assert!(!phone.status().needs_restart);
    }
    phone.close();
}

/// A restored phone and a phone that starts again have what the user switched last.
#[test]
fn a_switch_holds_over_a_restore_and_a_start() {
    let temp = Temp::new("live-settings-start");
    initial(&temp.0);
    let (phone, owner) = open(&temp.0);
    let model = model::known("NHM-5").unwrap();
    let switch = |on: bool| {
        let wanted = {
            let mut settings = owner.settings.lock().unwrap();
            (settings.fake_network, settings.internet) = (on, on);
            settings.clone()
        };
        phone.compare(&wanted, Some(&model));
    };
    let has = || inspect(&phone, |p| (p.machine.has_network(), p.internet().is_on()));
    switch(true);
    let with = phone.take_snapshot().unwrap();
    switch(false);
    let without = phone.take_snapshot().unwrap();
    // The network belongs to the moment, and the internet to the user.
    drop(phone.restore_snapshot(&with).unwrap());
    assert_eq!(has(), (true, false));
    drop(phone.restore_snapshot(&without).unwrap());
    assert_eq!(has(), (false, false));
    assert!(!phone.status().needs_restart);
    // An order that is still there when it starts again says nothing old.
    phone.pause(false);
    phone.restart();
    switch(true);
    ready(&phone);
    phone.compare(&owner.settings.lock().unwrap().clone(), Some(&model));
    assert_eq!(has(), (true, true));
    phone.close();
}

/// Run it for so long, as the runner does, with the packets that it sends.
fn go(phone: &mut Machine, hz: u64, ms: u64) {
    for _ in 0..ms / 10 {
        phone.machine.run(hz / 100).unwrap();
        phone.exchange_packets();
    }
}

fn open_dct3(code: &str, wants: Settings, folder: &Path) -> (Phone, Arc<Model>) {
    let model = model::known(code).unwrap();
    let state = Arc::new(OwnerState {
        settings: Mutex::new(wants), model: Mutex::new(model.clone()), number: Mutex::new(None),
        firmware: Mutex::new(Some(dct3_firmware(code).parent().unwrap().to_path_buf())),
    });
    let phone = Phone::of(model.clone(), Storage::open(folder).unwrap(), Files::default(), Box::new(TestOwner(state))).unwrap();
    phone.start();
    started(&phone);
    (phone, model)
}

/// With only the switch, while it runs: the settings come, and with them it opens its home page.
#[test]
fn a_3410_that_runs_goes_online_without_a_start() {
    if !dct3_firmware("NHM-2").exists() { return println!("skipped: retail firmware not present"); }
    let temp = Temp::new("live-internet-3410");
    let wants = Settings { fake_network: true, ..settings() };
    let (phone, model) = open_dct3("NHM-2", wants.clone(), &temp.0);
    let hz = model.hz.0;
    inspect(&phone, move |p| go(p, hz, 20_000));
    phone.compare(&Settings { internet: true, ..wants }, Some(&model));
    assert!(!phone.status().needs_restart);
    let online = inspect(&phone, move |p| {
        assert!(p.machine.is_sending_settings(), "the settings are on their way");
        go(p, hz, 20_000);
        assert!(!p.machine.is_sending_settings());
        // Options / Save, then Menu / Services / Home
        for (key, ms) in [(Key::SoftLeft, 900), (Key::Down, 700), (Key::SoftLeft, 6000), (Key::SoftLeft, 900), (Key::Up, 900), (Key::SoftLeft, 1200), (Key::SoftLeft, 20_000)] {
            p.set_key(key, true);
            go(p, hz, 200);
            p.set_key(key, false);
            go(p, hz, ms);
        }
        p.machine.is_connected()
    });
    assert!(online, "it has a connection");
    phone.close();
}

/// It gets the message and the date, and loses the network and finds it again.
#[test]
fn a_2700_that_runs_takes_the_internet_and_the_network_without_a_start() {
    if !rm561_firmware().exists() { return println!("skipped: retail firmware not present"); }
    let temp = Temp::new("live-internet-2700");
    let (phone, _) = open_rm561(&temp.0); // with no network
    started(&phone);
    let model = model::known("RM-561").unwrap();
    let hz = model.hz.0;
    phone.compare(&switched(|s| (s.fake_network, s.internet) = (true, true)), Some(&model));
    assert!(!phone.status().needs_restart);
    inspect(&phone, move |p| {
        assert!(p.machine.is_sending_settings() && p.machine.rap().unwrap().is_correcting());
        for _ in 0..60 {
            go(p, hz, 1000);
            if !p.machine.is_sending_settings() { return; }
        }
        panic!("it does not find the network, or takes no settings from it");
    });
    for on in [false, true] {
        phone.compare(&switched(|s| (s.fake_network, s.internet) = (on, true)), Some(&model));
        assert_eq!(inspect(&phone, move |p| {
            go(p, hz, 3000);
            (p.machine.has_network(), p.machine.rap_mut().unwrap().restart().is_some())
        }), (on, false));
    }
    assert!(!phone.status().needs_restart);
    // with the signal that its user has chosen
    phone.choose(Chosen { bars: Some(1), ..Chosen::default() });
    phone.pause(false);
    let weak = |phone: &Phone| {
        let until = Instant::now() + PATIENCE;
        while !inspect(phone, |p| serde_json::to_string(&p.snapshot().unwrap()).unwrap()).contains(r#""level":-100,"#) {
            assert!(Instant::now() < until, "a weak signal");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    weak(&phone);
    for on in [false, true] {
        phone.compare(&switched(|s| (s.fake_network, s.internet) = (on, true)), Some(&model));
    }
    weak(&phone);
    phone.close();
}

/// The user asks for the settings once more, and the network goes before they are there.
#[test]
fn settings_that_were_asked_for_come_when_the_network_is_back() {
    if !dct3_firmware("NHM-2").exists() { return println!("skipped: retail firmware not present"); }
    let temp = Temp::new("live-settings-asked");
    let wants = Settings { fake_network: true, internet: true, ..settings() };
    let (phone, model) = open_dct3("NHM-2", wants.clone(), &temp.0);
    let hz = model.hz.0;
    // the first ones have come
    phone.pause(false);
    let until = Instant::now() + PATIENCE;
    while inspect(&phone, |p| p.machine.is_sending_settings()) || !temp.0.join(crate::storage::OFFERED).exists() {
        assert!(Instant::now() < until, "the first settings come");
        std::thread::sleep(Duration::from_millis(20));
    }
    phone.pause(true);
    let switch = |on: bool| phone.compare(&Settings { fake_network: on, ..wants.clone() }, Some(&model));
    let sending = || inspect(&phone, |p| p.machine.is_sending_settings());
    switch(false);
    switch(true);
    assert!(!sending(), "they do not come twice by themselves");
    phone.send_settings();
    assert!(sending());
    switch(false);
    assert!(!sending());
    switch(true);
    assert!(sending(), "the wish is forgotten");
    inspect(&phone, move |p| go(p, hz, 1000));
    phone.close();
}

/// The phone is being loaded, and there is nothing yet to compare the settings with.
#[test]
fn a_switch_counts_while_a_start_loads_the_phone() {
    let model = model::known("NHM-5").unwrap();
    for (on, sim) in [(true, true), (true, false), (false, false)] {
        let temp = Temp::new("live-settings-loading");
        initial(&temp.0);
        let (phone, owner) = open(&temp.0);
        phone.pause(false);
        // the start waits for the model, after it has read the settings
        let held = owner.model.lock().unwrap();
        phone.restart();
        let until = Instant::now() + PATIENCE;
        while phone.shared.booted.lock().unwrap().is_some() {
            assert!(Instant::now() < until, "it starts again");
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(50));
        let wanted = {
            let mut settings = owner.settings.lock().unwrap();
            (settings.fake_network, settings.internet, settings.fake_sim) = (on, on, sim);
            settings.clone()
        };
        phone.compare(&wanted, Some(&model));
        drop(held);
        ready(&phone);
        assert_eq!(inspect(&phone, |p| (p.machine.has_network(), p.internet().is_on())), (on, on));
        assert_eq!(phone.status().needs_restart, !sim, "the card needs a start");
        phone.close();
    }
}
