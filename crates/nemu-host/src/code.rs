//! The JIT's compiled code of each phone, from one session to the next.
//!
//! **Whoever can change these files runs code in Nemu.** So they lie in a private folder that the
//! frontend names, never in that of a phone, and neither a copy nor a file of a phone has them.
//! Nothing that such a file says has a part in which one is read: its name is the phone's id, which
//! Nemu makes. A file or folder is refused unless it is this user's alone.
//!
//! A file is deleted when it is read, and written again at the end. If its code ever ends the
//! process, the next start is without it.

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;

use rustix::fs::{fstat, mkdir, open, openat, renameat, unlinkat, AtFlags, Dir, FileType, Mode, OFlags, Stat};
use rustix::io::Errno;
use rustix::process::geteuid;

use crate::complain::complain;

/// The code of a phone after much use takes about 14 MB.
const LARGEST: u64 = 24 << 20;
const FOLDER: &str = "code";

/// The folder with all of them. Files are reached only through it, so nobody can put another one in
/// its place.
pub(crate) struct Cache(File);

/// The place of one phone in it.
#[derive(Clone)]
pub(crate) struct Place {
    cache: Arc<Cache>,
    id: String,
}

/// Is this the user's, and can nobody else change it?
fn is_private(stat: &Stat) -> bool {
    stat.st_uid == geteuid().as_raw() && stat.st_mode & 0o022 == 0
}

/// Nemu's own ids are hexadecimal, some with hyphens.
fn is_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit() || b"abcdef-".contains(&b))
}

impl Cache {
    /// In `folder`, which is made if there is none. `None` if this is not private; then there is no
    /// saved code.
    pub fn new(folder: &Path) -> Option<Self> {
        std::fs::create_dir_all(folder).ok()?;
        let path = folder.join(FOLDER);
        match mkdir(&path, Mode::RWXU) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(_) => return None,
        }
        let folder = open(&path, OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty()).ok()?;
        if !fstat(&folder).is_ok_and(|s| is_private(&s)) {
            complain(format_args!("{}: others can write here, so no compiled code is kept", path.display()));
            return None;
        }
        Some(Self(folder.into()))
    }

    fn delete(&self, name: &str) {
        let _ = unlinkat(&self.0, name, AtFlags::empty()); // there may be none
    }

    /// Delete what is of no phone in this list.
    pub fn tidy(&self, ids: &[String]) {
        let Ok(files) = Dir::read_from(&self.0) else { return };
        for name in files.flatten().filter_map(|f| f.file_name().to_str().ok().map(str::to_owned)) {
            if name != "." && name != ".." && !ids.contains(&name) {
                self.delete(&name);
            }
        }
    }
}

impl Place {
    pub fn new(cache: &Arc<Cache>, id: &str) -> Option<Self> {
        is_id(id).then(|| Self { cache: cache.clone(), id: id.into() })
    }

    pub fn delete(&self) {
        self.cache.delete(&self.id);
    }

    /// Read the code and delete it.
    pub fn take(&self) -> Option<Vec<u8>> {
        // Without waiting for a pipe that somebody has put there.
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = openat(&self.cache.0, &self.id[..], flags, Mode::empty());
        self.delete();
        let file = File::from(file.ok()?);
        let stat = fstat(&file).ok()?;
        // It has no other name any more; one would be another way to it.
        let its_own = is_private(&stat) && FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile && stat.st_nlink == 0;
        if !its_own || stat.st_size as u64 > LARGEST {
            return None;
        }
        let mut code = Vec::with_capacity(stat.st_size as usize);
        file.take(LARGEST).read_to_end(&mut code).ok()?;
        Some(code)
    }

    /// Without any code, keep what there is. Not for the user to hear of when it fails.
    pub fn write(&self, code: &[u8]) {
        if code.is_empty() || code.len() as u64 > LARGEST {
            return;
        }
        let part = format!("{}.part", self.id);
        self.cache.delete(&part);
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let file = openat(&self.cache.0, &part[..], flags, Mode::RUSR | Mode::WUSR).map(File::from);
        // Not synced: a torn file has a wrong checksum.
        let written = file.map_err(Into::into).and_then(|mut file| file.write_all(code));
        let done = written.and_then(|()| Ok(renameat(&self.cache.0, &part[..], &self.cache.0, &self.id[..])?));
        if let Err(e) = done {
            complain(format_args!("no compiled code is kept: {e}"));
            self.cache.delete(&part);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};
    use std::path::PathBuf;

    use super::*;
    use crate::storage::testing::Temp;

    const ID: &str = "0123456789abcdef";

    fn place(temp: &Temp) -> Place {
        Place::new(&Arc::new(Cache::new(&temp.0).unwrap()), ID).unwrap()
    }

    fn file(temp: &Temp) -> PathBuf {
        temp.0.join(FOLDER).join(ID)
    }

    fn mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn code_is_read_once_and_only_the_user_can() {
        let temp = Temp::new("code");
        let place = place(&temp);
        assert_eq!(place.take(), None);
        place.write(b"old");
        place.write(b"new");
        place.write(b"");
        for (path, wanted) in [(temp.0.join(FOLDER), 0o700), (file(&temp), 0o600)] {
            assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o777, wanted);
        }
        assert_eq!(fs::read_dir(temp.0.join(FOLDER)).unwrap().count(), 1);
        assert_eq!((place.take(), place.take()), (Some(b"new".to_vec()), None));
        place.write(&vec![0; LARGEST as usize + 1]);
        assert!(!file(&temp).exists());
    }

    #[test]
    fn a_file_that_somebody_else_may_have_made_is_refused() {
        let temp = Temp::new("code-refused");
        let place = place(&temp);
        for wrong in [0o620, 0o602, 0o666] {
            place.write(b"code");
            mode(&file(&temp), wrong);
            assert_eq!(place.take(), None, "{wrong:o}");
            assert!(!file(&temp).exists(), "it is not tried again");
        }
        let outside = temp.0.join("outside");
        fs::write(&outside, "code").unwrap();
        mode(&outside, 0o600);
        symlink(&outside, file(&temp)).unwrap();
        assert_eq!(place.take(), None, "a link");
        fs::hard_link(&outside, file(&temp)).unwrap();
        assert_eq!(place.take(), None, "a file with a second name");
        fs::create_dir(file(&temp)).unwrap();
        assert_eq!(place.take(), None);
        fs::remove_dir(file(&temp)).unwrap();
        fs::File::create(file(&temp)).unwrap().set_len(LARGEST + 1).unwrap();
        mode(&file(&temp), 0o600);
        assert_eq!(place.take(), None, "too large");
        assert_eq!(fs::read(&outside).unwrap(), b"code", "nothing outside is touched");
        // Writing does not follow a link either.
        symlink(&outside, file(&temp).with_extension("part")).unwrap();
        place.write(b"evil");
        assert_eq!((fs::read(&outside).unwrap(), place.take()), (b"code".to_vec(), Some(b"evil".to_vec())));
    }

    #[test]
    fn a_folder_of_others_is_not_used() {
        let temp = Temp::new("code-folder");
        place(&temp);
        mode(&temp.0.join(FOLDER), 0o770);
        assert!(Cache::new(&temp.0).is_none());
        fs::remove_dir(temp.0.join(FOLDER)).unwrap();
        fs::create_dir(temp.0.join("elsewhere")).unwrap();
        symlink(temp.0.join("elsewhere"), temp.0.join(FOLDER)).unwrap();
        assert!(Cache::new(&temp.0).is_none());
        // This folder is of root, unless the test is.
        if !geteuid().is_root() {
            assert!(!fstat(File::open("/").unwrap()).is_ok_and(|s| is_private(&s)));
        }
    }

    #[test]
    fn a_name_leads_nowhere_else() {
        let temp = Temp::new("code-names");
        let cache = Arc::new(Cache::new(&temp.0).unwrap());
        for bad in ["", ".", "..", "../x", "a/b", "A", "x", "a.part", "a\0", &"a".repeat(65)] {
            assert!(Place::new(&cache, bad).is_none(), "{bad}");
        }
        for id in ["aa", "bb-cc"] {
            Place::new(&cache, id).unwrap().write(b"code");
        }
        cache.tidy(&["aa".into()]);
        assert_eq!(fs::read_dir(temp.0.join(FOLDER)).unwrap().map(|f| f.unwrap().file_name()).collect::<Vec<_>>(), ["aa"]);
    }
}
