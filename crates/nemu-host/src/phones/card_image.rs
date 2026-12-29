//! Raw card images, kept with the phone only after a complete import.
use std::io::{Read, Seek, SeekFrom, Write};

use super::*;
use super::export::{Part, pieces};

const PIECE: usize = 1 << 20;
const LARGEST: u64 = 32 << 30;

fn image(file: &mut File) -> Result<u64, Stopped> {
    let size = file.metadata()?.len();
    let mut first = [0; 512];
    file.seek(SeekFrom::Start(0))?;
    if !(512..=LARGEST).contains(&size) || size % 512 != 0 || file.read_exact(&mut first).is_err()
        || first[510..] != [0x55, 0xaa] && first != [0; 512]
    {
        return Err(stop("This is no image of a memory card."));
    }
    Ok(size)
}

/// Preserve holes, but always give the saved image its full logical size.
fn copy(from: &mut File, to: &mut File, size: u64, progress: &Progress) -> Result<(), Stopped> {
    progress.total.store(size, Ordering::Relaxed);
    progress.more(0)?;
    to.set_len(size)?;
    let mut buffer = vec![0; PIECE];
    let mut done = 0;
    for n in pieces(from, size)? {
        let at = u64::from(n) * PIECE as u64;
        let bytes = &mut buffer[..(size - at).min(PIECE as u64) as usize];
        from.seek(SeekFrom::Start(at))?;
        from.read_exact(bytes)?;
        if bytes.iter().any(|&b| b != 0) {
            to.seek(SeekFrom::Start(at))?;
            to.write_all(bytes)?;
        }
        progress.more((at - done) as usize + bytes.len())?;
        done = at + bytes.len() as u64;
    }
    progress.more((size - done) as usize)?;
    to.sync_all()?;
    progress.more(0)
}

impl Phones {
    /// Replace the phone's own card atomically. A failed or cancelled copy leaves its card alone.
    /// A running phone sees the replacement as taking its card out and putting the new one in.
    pub fn import_card(&self, id: &str, from: &Path, progress: &Progress) -> Result<(), Stopped> {
        let dir = self.folder.dir(id)?;
        let mut source = File::open(from)?;
        let size = image(&mut source)?;
        let (part, mut target) = Part::new(&own_card(&dir))?;
        copy(&mut source, &mut target, size, progress)?;
        drop(target);
        let _list = self.folder.lock()?;
        self.folder.dir(id)?;
        let mut description = read(&dir).ok_or(stop("Its description is damaged."))?;
        if !self.folder.model(&description)?.card_slot() {
            return Err(stop("This phone has no memory card slot."));
        }
        let phone = self.phone(self.handle(id));
        let _lock = if phone.is_none() { Some(lock(&dir)?) } else { None };
        let (inside, file) = card(&dir, &description);
        if let Some(phone) = &phone { phone.insert_card(false); }
        let held = phone.as_ref().map(|p| p.hold()).transpose();
        let result = (|| {
            let _held = held?;
            progress.more(0)?;
            // Prepare the description before replacing anything. If writing it fails, the old card stays.
            // Keep the old image until both changes succeed, so an I/O failure can roll back.
            let old = own_card(&dir);
            let backup = dir.join("card.previous");
            let had = old.exists();
            if had { fs::rename(&old, &backup)?; }
            if let Err(e) = fs::rename(&part.part, &old) {
                if had { fs::rename(&backup, &old)?; }
                return Err(e.into());
            }
            description.insert("card_file".into(), "".into());
            description.insert("card".into(), inside.into());
            if let Err(e) = write(&dir, &description) {
                fs::remove_file(&old)?;
                if had { fs::rename(&backup, &old)?; }
                return Err(e.into());
            }
            if had { let _ = fs::remove_file(&backup); }
            Ok(())
        })();
        if let Some(phone) = &phone {
            phone.set_card(inside, if result.is_ok() { None } else { file });
        }
        self.folder.look();
        result
    }

    /// Save a raw image. While a phone is on, its card must be out. Existing output stays on failure.
    pub fn save_card(&self, id: &str, to: &Path, progress: &Progress) -> Result<(), Stopped> {
        let _list = self.folder.lock()?;
        let dir = self.folder.dir(id)?;
        let description = read(&dir).ok_or(stop("Its description is damaged."))?;
        let (inside, file) = card(&dir, &description);
        let phone = self.phone(self.handle(id));
        if inside && (phone.as_ref().is_some_and(|p| p.with_status(|s| s.state.on())) || phone.is_none() && is_open(&dir)) {
            return Err(stop("Take the card out first."));
        }
        // Exclusive access also catches a card held by another process or another phone. In a page there is no other.
        let mut source = File::options().read(true).write(true).open(file.unwrap_or_else(|| own_card(&dir)))?;
        #[cfg(not(target_family = "wasm"))]
        source.try_lock().map_err(|_| stop("Take the card out first."))?;
        let size = image(&mut source)?;
        let parent = to.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        if export::room(parent).is_some_and(|room| room < size) {
            return Err(stop(format!("There is not enough space for {} GB.", size.div_ceil(1 << 30))));
        }
        let (part, mut target) = Part::new(to)?;
        copy(&mut source, &mut target, size, progress)?;
        drop(target);
        fs::rename(&part.part, &part.to)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::testing::Temp;

    #[test]
    fn import_save_and_cancel_keep_the_old_files() {
        let temp = Temp::new("card-image");
        let phones = Phones::new(&temp.0.join("data"), None, None, Legacy::default()).unwrap();
        let id = phones.add("RM-561", None, None, "Snake", BUILT_IN).unwrap();
        let source = temp.0.join("source.img");
        let mut file = File::create(&source).unwrap();
        file.set_len(2 << 20).unwrap();
        file.seek(SeekFrom::Start(512)).unwrap();
        file.write_all(b"photo").unwrap();
        drop(file);
        let progress = Progress::default();
        phones.import_card(&id, &source, &progress).unwrap();
        assert_eq!(progress.done.load(Ordering::Relaxed), 2 << 20);
        assert_eq!(phones.list()[0]["ownCard"], true);
        assert_eq!(phones.list()[0]["cardFile"], "");
        let saved = temp.0.join("saved.img");
        phones.save_card(&id, &saved, &Progress::default()).unwrap();
        assert_eq!(fs::read(&saved).unwrap(), fs::read(&source).unwrap());
        let cancelled = Progress::default();
        cancelled.cancelled.store(true, Ordering::Relaxed);
        fs::write(&source, "wrong").unwrap();
        assert!(phones.import_card(&id, &source, &Progress::default()).is_err());
        fs::write(&source, vec![0; 512]).unwrap();
        assert_eq!(phones.import_card(&id, &source, &cancelled), Err(Stopped::Cancelled));
        let own = temp.0.join("data/phones").join(&id).join("card.img");
        assert_eq!(fs::read(&own).unwrap(), fs::read(&saved).unwrap());
        assert_eq!(phones.save_card(&id, &saved, &cancelled), Err(Stopped::Cancelled));
        assert_eq!(fs::read(&own).unwrap(), fs::read(&saved).unwrap());
        assert!(!fs::read_dir(own.parent().unwrap()).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".part")));
    }
}
