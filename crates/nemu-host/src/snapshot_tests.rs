use super::*;
use crate::machine::AnyMachine;
use crate::storage::{Rest, testing::{self, Temp}};

fn image() -> Vec<u8> {
    let mut image = vec![0xFF; 2 << 20];
    // b . : no firmware or private phone contents are needed for storage transactions.
    image[0x40..0x44].copy_from_slice(&0xEAFF_FFFE_u32.to_be_bytes());
    image
}

fn settings() -> Settings {
    Settings { identity: Default::default(), fake_sim: true, fake_network: false,
        internet: false, adapter: None, https_proxy: false, simplify_pages: false }
}

struct OwnerState {
    settings: Mutex<Settings>,
    model: Mutex<Arc<Model>>,
    number: Mutex<Option<String>>,
}

struct TestOwner(Arc<OwnerState>);

impl Owner for TestOwner {
    fn settings(&self) -> Result<Settings, String> { Ok(self.0.settings.lock().unwrap().clone()) }
    fn boots(&self) -> Result<Settings, String> { self.settings() }
    fn model(&self) -> Result<Arc<Model>, String> { Ok(self.0.model.lock().unwrap().clone()) }
    fn firmware(&self) -> Result<Vec<PathBuf>, String> { Err("test phone already has storage".into()) }
    fn jit(&self) -> bool { false }
    fn quick_start(&self) -> bool { false }
    fn number(&self) -> Option<String> { self.0.number.lock().unwrap().clone() }
}

fn inspect<T: Send + 'static>(phone: &Phone, inspect: impl FnOnce(&mut Machine) -> T + Send + 'static) -> T {
    let (done, result) = mpsc::channel();
    phone.order(Order::Inspect(Box::new(move |machine| { let _ = done.send(inspect(machine)); })));
    result.recv_timeout(Duration::from_secs(5)).expect("the runner answers")
}

fn stored(phone: &Phone) -> (Vec<u8>, Rest) {
    inspect(phone, |phone| {
        let (flash, rest) = phone.machine.saved();
        (flash.to_vec(), rest)
    })
}

fn initial(folder: &Path) {
    let storage = Storage::open(folder).unwrap();
    storage.save(&image(), &Rest { rtc: [32, 0, 0, 0], sim: None }, SystemTime::now(), &[]).unwrap();
}

fn open(folder: &Path) -> (Phone, Arc<OwnerState>) {
    let model = model::known("NHM-5").unwrap();
    let state = Arc::new(OwnerState { settings: Mutex::new(settings()), model: Mutex::new(model.clone()), number: Mutex::new(None) });
    let storage = Storage::open(folder).unwrap();
    let phone = Phone::of(model, storage, Files::default(), Box::new(TestOwner(state.clone()))).unwrap();
    phone.start();
    inspect(&phone, |phone| {
        let AnyMachine::Dct3(machine) = &mut phone.machine else { panic!("a 3310") };
        // Make its display nonempty so the normal runner reaches its running state.
        for (register, value) in [(0x6E, 0x20), (0x6E, 0x0C), (0x2E, 1), (0x33, 2)] {
            machine.cpu.bus_mut().write8(0x2_0000 + (register ^ 3), value).unwrap();
        }
    });
    let until = Instant::now() + Duration::from_secs(3);
    let mut seen = 0;
    while !phone.status().state.awake() {
        assert!(Instant::now() < until, "the synthetic phone starts");
        seen = phone.wait_for_change(seen, Duration::from_millis(100)).unwrap();
    }
    phone.pause(true);
    inspect(&phone, |_| ()); // A runner-order barrier, not a timed wait.
    (phone, state)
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
    let until = Instant::now() + Duration::from_secs(2);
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
fn host_snapshot_refuses_changed_setup_before_pausing_or_writing() {
    let temp = Temp::new("host-snapshot-config");
    initial(&temp.0);
    let (phone, owner) = open(&temp.0);
    let snapshot = phone.take_snapshot().unwrap();
    let before = stored(&phone);
    let original = std::fs::read(temp.0.join("state/nor.bin")).unwrap();
    owner.settings.lock().unwrap().fake_network = true;
    assert!(phone.restore_snapshot(&snapshot).err().unwrap().contains("network settings changed"));
    owner.settings.lock().unwrap().fake_network = false;
    owner.settings.lock().unwrap().fake_sim = false;
    assert!(phone.restore_snapshot(&snapshot).err().unwrap().contains("SIM or network settings changed"));
    owner.settings.lock().unwrap().fake_sim = true;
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
fn host_snapshot_write_failures_keep_live_state_and_block_unsafe_saves() {
    for (point, blocks) in [("staged", false), ("new-moved", true)] {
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
    let until = Instant::now() + Duration::from_secs(2);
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
fn host_snapshot_other_family_and_closed_phone_return_existing_string_errors() {
    let temp = Temp::new("host-snapshot-unsupported");
    let model = model::known("RM-561").unwrap();
    let storage = Storage::open(&temp.0).unwrap();
    let state = Arc::new(OwnerState { settings: Mutex::new(settings()), model: Mutex::new(model.clone()), number: Mutex::new(None) });
    let phone = Phone::of(model, storage, Files::default(), Box::new(TestOwner(state))).unwrap();
    assert!(phone.take_snapshot().err().unwrap().contains("not supported"));
    phone.close();
    assert!(phone.take_snapshot().err().unwrap().contains("not running"));
}
