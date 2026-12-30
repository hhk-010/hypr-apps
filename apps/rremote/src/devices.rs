//! The phones that turned their bell on, kept in `push.json` with the key
//! their messages are signed with and how far their downloads are told. The
//! file is for this user only: the key could write to the phones, and each
//! address is one's own.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use crate::push::{Signer, Subscription};

/// A phone that is set up again leaves its old address behind until the push
/// service calls that gone, so there is an end to how many are kept.
const MOST: usize = 10;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Kept {
    key: String,
    /// Unix seconds: downloads finished by then are told, or older than the first phone.
    #[serde(default)]
    downloads_since: u64,
    #[serde(default)]
    phones: Vec<Subscription>,
}

pub struct Devices {
    file: PathBuf,
    pub signer: Signer,
    kept: Mutex<Kept>,
}

impl Devices {
    /// Reads `file`. A missing one is a new key and no phones, and so is a
    /// broken one, which is said: a phone subscribes again when it next opens
    /// the page, as its subscription holds only for the key that was lost.
    pub fn open(file: PathBuf) -> (Self, Option<String>) {
        let read = match fs::read_to_string(&file) {
            Ok(text) => serde_json::from_str::<Kept>(&text)
                .map_err(|error| error.to_string())
                .and_then(|kept| Ok((Signer::read(&kept.key).ok_or("its key cannot be read")?, kept)))
                .map_err(Some),
            Err(error) if error.kind() == ErrorKind::NotFound => Err(None),
            Err(error) => Err(Some(error.to_string())),
        };
        let (signer, kept, problem) = match read {
            Ok((signer, kept)) => (signer, kept, None),
            Err(problem) => {
                let key = Signer::generate();
                let signer = Signer::read(&key).expect("a key made here can be read");
                let says = problem.map(|problem| format!("{}: {problem}. Starting with no phones.", file.display()));
                (signer, Kept { key, ..Kept::default() }, says)
            }
        };
        (Self { file, signer, kept: Mutex::new(kept) }, problem)
    }

    pub fn phones(&self) -> Vec<Subscription> {
        self.lock().phones.clone()
    }

    /// Keeps `phone`, and says whether it is a new one. The first one hears of
    /// what finishes from `now` (Unix seconds) on.
    pub fn add(&self, phone: Subscription, now: u64) -> Result<bool, String> {
        self.change(|kept| {
            if kept.phones.is_empty() {
                kept.downloads_since = now;
            }
            let before = kept.phones.len();
            kept.phones.retain(|other| other.endpoint != phone.endpoint);
            let new = kept.phones.len() == before;
            kept.phones.push(phone);
            let extra = kept.phones.len().saturating_sub(MOST);
            kept.phones.drain(..extra);
            new
        })
    }

    pub fn forget(&self, endpoint: &str) -> Result<(), String> {
        self.change(|kept| kept.phones.retain(|phone| phone.endpoint != endpoint))
    }

    pub fn downloads_since(&self) -> u64 {
        self.lock().downloads_since
    }

    pub fn downloads_told(&self, since: u64) -> Result<(), String> {
        self.change(|kept| kept.downloads_since = since)
    }

    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes what is kept once it is on disk, so a failed write changes nothing.
    fn change<T>(&self, change: impl FnOnce(&mut Kept) -> T) -> Result<T, String> {
        let mut kept = self.lock();
        let mut next = kept.clone();
        let result = change(&mut next);
        self.write(&next).map_err(|error| format!("Could not write {}: {error}", self.file.display()))?;
        *kept = next;
        Ok(result)
    }

    /// Beside its place and then renamed onto it, so a crash leaves the old one whole.
    fn write(&self, kept: &Kept) -> std::io::Result<()> {
        if let Some(folder) = self.file.parent() {
            fs::create_dir_all(folder)?;
        }
        let new = self.file.with_extension("json.new");
        // One left by a crash would keep its own permissions.
        let _ = fs::remove_file(&new);
        let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
        file.write_all(&serde_json::to_vec_pretty(kept)?)?;
        file.sync_all()?;
        fs::rename(&new, &self.file)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::push::tests::phone;

    fn open(folder: &tempfile::TempDir) -> (Devices, Option<String>) {
        Devices::open(folder.path().join("state/push.json"))
    }

    #[test]
    fn the_phones_and_the_key_outlive_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let (devices, problem) = open(&folder);
        assert_eq!((problem, devices.phones()), (None, vec![]));
        assert_eq!(devices.add(phone("a"), 100), Ok(true));
        assert_eq!(devices.add(phone("b"), 200), Ok(true));
        devices.downloads_told(150).unwrap();
        let (again, problem) = open(&folder);
        assert_eq!((problem, again.phones(), again.downloads_since()), (None, vec![phone("a"), phone("b")], 150));
        assert_eq!(again.signer.public_key(), devices.signer.public_key());
    }

    #[test]
    fn only_this_user_can_read_the_file() {
        let folder = tempfile::tempdir().unwrap();
        open(&folder).0.add(phone("a"), 1).unwrap();
        let mode = fs::metadata(folder.path().join("state/push.json")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_phone_that_subscribes_again_is_kept_once() {
        let folder = tempfile::tempdir().unwrap();
        let (devices, _) = open(&folder);
        assert_eq!(devices.add(phone("a"), 100), Ok(true));
        assert_eq!(devices.add(phone("a"), 200), Ok(false));
        assert_eq!((devices.phones().len(), devices.downloads_since()), (1, 100));
        devices.forget(&phone("a").endpoint).unwrap();
        assert_eq!(devices.phones(), []);
        // Nothing that finished while no phone listened is told later.
        devices.add(phone("a"), 300).unwrap();
        assert_eq!(devices.downloads_since(), 300);
    }

    #[test]
    fn the_oldest_phone_goes_when_there_are_too_many() {
        let folder = tempfile::tempdir().unwrap();
        let (devices, _) = open(&folder);
        for number in 0..=MOST {
            devices.add(phone(&number.to_string()), 1).unwrap();
        }
        let phones = devices.phones();
        assert_eq!((phones.len(), &phones[0]), (MOST, &phone("1")));
    }

    #[test]
    fn a_broken_file_says_so_and_starts_anew() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("state")).unwrap();
        for broken in ["{", r#"{"key": "AAAA"}"#] {
            fs::write(folder.path().join("state/push.json"), broken).unwrap();
            let (devices, problem) = open(&folder);
            assert!(problem.unwrap().contains("push.json"));
            assert_eq!(devices.add(phone("a"), 1), Ok(true));
        }
    }

    #[test]
    fn a_phone_that_cannot_be_written_down_is_not_kept() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("state"), "a file where the folder goes").unwrap();
        let devices = open(&folder).0;
        assert!(devices.add(phone("a"), 1).unwrap_err().contains("push.json"));
        assert_eq!(devices.phones(), []);
    }
}
