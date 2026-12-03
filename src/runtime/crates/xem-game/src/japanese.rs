//! The Japanese release's text, movies and voices read from the player's
//! discs on a worker thread (`xem_core::japanese::read`, about 5 s natively
//! for both pairs of discs), or the package an earlier read of the same
//! discs left in the host's cache directory. The desktop reads the Japanese
//! discs beside its boot disc (`boot`), Android the documents the player
//! imported (xem-android); each then gives the package and the drive's
//! readers of the Japanese discs to `Runtime::prepare_japanese`.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

pub use xem_core::japanese::Japanese;
use xem_disc::SectorSource;

/// A disc image of the player's that the reader opens again on its own
/// thread: each reader has its own handle and CHD cache, so the game's
/// drive goes on reading the same image meanwhile.
pub trait Image: Send {
    /// Another reader of the image.
    fn open(&self) -> Result<Box<dyn SectorSource>, String>;
    /// What names the image's bytes in the cache without reading them (its
    /// file's identity, [`file_stamp`]), or None.
    fn stamp(&self) -> Option<String>;
}

/// An image file by its path (`xem_disc::open_path`'s kinds).
impl Image for PathBuf {
    fn open(&self) -> Result<Box<dyn SectorSource>, String> {
        xem_disc::open_path(self).map_err(|error| format!("{}: {error}", self.display()))
    }

    /// A cue also contributes its track boundaries, even when several cues
    /// share a bin.
    fn stamp(&self) -> Option<String> {
        let mut stamp = Sha256::new();
        let track = if self.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("cue")) {
            let cue = std::fs::read_to_string(self).ok()?;
            stamp.update(cue.as_bytes());
            self.parent()?.join(xem_disc::parse_cue(&cue).ok()?.file)
        } else {
            self.clone()
        };
        let track = track.canonicalize().ok()?;
        stamp_file(stamp, track.as_os_str().as_encoded_bytes(), &std::fs::metadata(&track).ok()?)
    }
}

/// An open image file's identity, named by `name` (a document's URI): its
/// length and times, and on Unix its device and inode, so a file replaced
/// under the same name is read again.
pub fn file_stamp(name: &str, file: &std::fs::File) -> Option<String> {
    stamp_file(Sha256::new(), name.as_bytes(), &file.metadata().ok()?)
}

fn stamp_file(mut stamp: Sha256, name: &[u8], meta: &std::fs::Metadata) -> Option<String> {
    stamp.update(name);
    stamp.update(meta.len().to_le_bytes());
    stamp.update(meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos().to_le_bytes());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        for word in [meta.dev(), meta.ino(), meta.ctime() as u64, meta.ctime_nsec() as u64] {
            stamp.update(word.to_le_bytes());
        }
    }
    Some(hex_digest(&stamp.finalize()))
}

fn hex_digest(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(bytes.len() * 2);
    for b in bytes { write!(result, "{b:02x}").expect("write to string"); }
    result
}

/// A Japanese image being read, with the reader the worker opened.
type Opened = (u8, Box<dyn Image>, Box<dyn SectorSource>);

/// The package's path in `dir`: the North American discs present (`us`),
/// which have passed Redump's verification, and the Japanese discs' bytes.
/// CHDs carry a raw-data digest. For other Japanese images hash the data
/// track, including the one named by a cue, so replacing a disc invalidates
/// its extracted package; the hash is kept by the file's stamp
/// ([`Image::stamp`]), and computed only when `hash_tracks`.
fn package_path(dir: &Path, us: [bool; 2], japanese: &mut [Opened], hash_tracks: bool) -> Option<PathBuf> {
    let mut key = Sha256::new();
    key.update(b"XEM Japanese package 1");
    for (present, disc) in us.into_iter().zip([xem_disc::KnownDisc::Disc1, xem_disc::KnownDisc::Disc2]) {
        key.update(if present { disc.track_sha1() } else { [0; 20] });
    }
    for number in 1..=2 {
        let Some((_, image, source)) = japanese.iter_mut().find(|(n, _, _)| *n == number) else {
            key.update([0]);
            continue;
        };
        if let Some(hash) = source.chd_raw_sha1() {
            key.update([1]);
            key.update(hash);
        } else {
            key.update([2]);
            let stamp = image.stamp();
            let index = stamp.as_ref().map(|stamp| dir.join("tracks").join(stamp));
            if let Some(hash) = index.as_ref().and_then(|p| xem_storage::read(p, 32).ok()).filter(|b| b.len() == 32) {
                key.update(hash);
                continue;
            }
            if !hash_tracks { return None; }
            let mut digest = Sha256::new();
            let mut buffer = vec![0; 128 * xem_disc::SECTOR_SIZE];
            for lba in (0..source.sector_count()).step_by(128) {
                let n = (source.sector_count() - lba).min(128) as usize * xem_disc::SECTOR_SIZE;
                source.read_sectors(lba, &mut buffer[..n]).ok()?;
                digest.update(&buffer[..n]);
            }
            let hash = digest.finalize();
            if let Some(index) = index && image.stamp() == stamp { let _ = xem_storage::replace(&index, &hash); }
            key.update(hash);
        }
    }
    Some(dir.join(hex_digest(&key.finalize())))
}

const PACKAGE_LIMIT: usize = 32 * 1024 * 1024;

fn cached(path: &Path) -> Option<Japanese> {
    let bytes = xem_storage::read(path, PACKAGE_LIMIT + 32).ok()?;
    let (checksum, package) = bytes.split_at_checked(32)?;
    if Sha256::digest(package).as_slice() != checksum { return None; }
    let (found, used) = bincode::serde::decode_from_slice(package, bincode::config::standard().with_limit::<PACKAGE_LIMIT>()).ok()?;
    (used == package.len()).then_some(found)
}

/// Reads the Japanese release's text, movies and voices on a worker thread
/// from the North American discs `us` (by number) and the Japanese discs
/// `japanese` (with their numbers), or takes the package a read of the same
/// discs left in `cache` (a directory), and keeps a package it read there.
/// The package, or why the discs do not give one, arrives on the channel.
pub fn read(us: [Option<Box<dyn Image>>; 2], japanese: Vec<(u8, Box<dyn Image>)>, cache: Option<PathBuf>)
    -> std::io::Result<mpsc::Receiver<Result<Japanese, String>>> {
    let (send, receive) = mpsc::channel();
    std::thread::Builder::new().name("Japanese disc reader".into()).spawn(move || {
        let mut sources: Vec<Opened> = Vec::with_capacity(japanese.len());
        for (number, image) in japanese {
            match image.open() {
                Ok(source) => sources.push((number, image, source)),
                Err(error) => {
                    let _ = send.send(Err(error));
                    return;
                }
            }
        }
        let present = [us[0].is_some(), us[1].is_some()];
        let path = cache.as_deref().and_then(|dir| package_path(dir, present, &mut sources, false));
        if let Some(package) = path.as_deref().and_then(cached) {
            let _ = send.send(Ok(package));
            return;
        }
        let read = (|| {
            let open_us = |image: &Option<Box<dyn Image>>| image.as_ref().map(|image| image.open()).transpose();
            let (mut us1, mut us2) = (open_us(&us[0])?, open_us(&us[1])?);
            let mut jp: [Option<&mut dyn SectorSource>; 2] = [None, None];
            for (n, _, source) in &mut sources { jp[usize::from(*n - 1)] = Some(source.as_mut()); }
            xem_core::japanese::read([us1.as_deref_mut().map(|s| s as _), us2.as_deref_mut().map(|s| s as _)], jp)
        })();
        let package = read.as_ref().ok().and_then(|found| bincode::serde::encode_to_vec(found, bincode::config::standard()).ok());
        let _ = send.send(read);
        // A first-use language selection can proceed before raw track
        // fingerprinting finishes. The versioned package is published atomically.
        if let Some(package) = package.filter(|p| p.len() <= PACKAGE_LIMIT)
            && let Some(path) = path.or_else(|| cache.as_deref().and_then(|dir| package_path(dir, present, &mut sources, true)))
        {
            let mut bytes = Vec::with_capacity(32 + package.len());
            bytes.extend_from_slice(&Sha256::digest(&package));
            bytes.extend_from_slice(&package);
            if let Err(error) = xem_storage::replace(&path, &bytes) {
                eprintln!("Japanese package cache: {error}");
            }
        }
    })?;
    Ok(receive)
}
