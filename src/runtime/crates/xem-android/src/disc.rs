//! Disc import through the Storage Access Framework.
//!
//! SDL's open-file dialog is Android's ACTION_OPEN_DOCUMENT picker; the user's
//! choice comes back to `XemActivity` as a `content://` document URI. The
//! activity takes a persistable read grant on it and hands it over
//! ([`Java_dev_xem_app_XemActivity_nativeDocumentPicked`]), so the import
//! survives restarts: the URI is kept in the app's files directory and
//! reopened on the next start. SDL opens
//! the document through the ContentResolver (`SDL_IOFromFile`); its file
//! descriptor is duplicated into a Rust `File` and read in place by
//! `xem-disc` on a worker thread (no copy of the image is made).
//!
//! The Japanese release's discs are imported as the North American ones
//! are; [`JapaneseDiscs`] reads their text, movies and voices beside the
//! North American discs the game has (`xem_game::japanese`), again each
//! time a disc of either joins, as the player imports them one by one.

use sdl3_sys::everything::*;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fs::File;
use std::os::fd::BorrowedFd;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc;
use xem_disc::identify::hex;
use xem_disc::{FileReadAt, SectorSource, identify, japanese_disc, open_reader, verify};
use xem_game::japanese::{Image, Japanese};

use crate::app::log;

/// Documents the picker returned, for the main loop.
static PICKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Imported documents remembered across starts: both discs of both
/// releases and one more.
const REMEMBERED: usize = 5;

pub struct Identified {
    pub source: String,
    pub result: Result<String, String>,
    /// The document, open, when it is a Xenogears disc.
    pub disc: Option<Disc>,
}

/// A Xenogears disc imported.
pub struct Disc {
    pub number: u8,
    /// The Japanese release's (SLPS-01160, SLPS-01161), which the game
    /// never boots: its text, movies and voices are read beside the North
    /// American discs. A North American disc boots the game, or the drive's
    /// changer takes it.
    pub japanese: bool,
    pub document: Document,
}

/// An imported document, open. Each reader of its image (the game's drive,
/// the Japanese reader's on its thread) reads through a duplicate of its
/// descriptor, at offsets (`xem_disc::FileReadAt`).
pub struct Document {
    pub file: File,
    pub source: String,
}

impl Document {
    fn duplicate(&self) -> Result<Document, String> {
        let file = self.file.try_clone().map_err(|error| format!("{}: {error}", self.source))?;
        Ok(Document { file, source: self.source.clone() })
    }

    /// A reader of the document's image.
    pub fn reader(&self) -> Result<Box<dyn SectorSource>, String> {
        let file = self.duplicate()?.file;
        let reader = FileReadAt::new(file).map_err(|error| format!("{}: {error}", self.source))?;
        open_reader(reader).map_err(|error| format!("{}: {error}", self.source))
    }
}

impl Image for Document {
    fn open(&self) -> Result<Box<dyn SectorSource>, String> {
        self.reader()
    }

    /// The document's URI and its file's identity.
    fn stamp(&self) -> Option<String> {
        xem_game::japanese::file_stamp(&self.source, &self.file)
    }
}

/// The Japanese release's discs imported, and the reading of their text,
/// movies and voices beside the North American discs the game has.
#[derive(Default)]
pub struct JapaneseDiscs {
    /// The Japanese discs, by number.
    japanese: BTreeMap<u8, Document>,
    /// The North American discs the game has, by number.
    playing: [Option<Document>; 2],
    /// A disc joined since the last reading started.
    changed: bool,
    /// The reading under way, and the drive's readers of the Japanese discs it reads.
    reading: Option<(mpsc::Receiver<Result<Japanese, String>>, Vec<(u8, Box<dyn SectorSource>)>)>,
}

/// A reading finished: what it read, and the drive's readers of its Japanese discs.
pub type Read = Result<(Japanese, Vec<(u8, Box<dyn SectorSource>)>), String>;

impl JapaneseDiscs {
    /// A Japanese disc imported (in place of one of its number imported before).
    pub fn add_japanese(&mut self, number: u8, document: Document) {
        self.japanese.insert(number, document);
        self.changed = true;
    }

    /// A North American disc the game has now.
    pub fn add_playing(&mut self, number: u8, document: Document) {
        self.playing[usize::from(number - 1)] = Some(document);
        self.changed = true;
    }

    /// Starts reading when a disc joined since the last reading, there are
    /// Japanese discs and the game has a North American one, with the
    /// package cache in `cache`: which discs it reads, or why it could not
    /// start. A reading under way is forgotten; its thread ends by itself.
    pub fn start(&mut self, cache: Option<&Path>) -> Option<Result<String, String>> {
        if !self.changed || self.japanese.is_empty() || self.playing.iter().all(Option::is_none) {
            return None;
        }
        self.changed = false;
        self.reading = None;
        let image = |document: &Document| document.duplicate().map(|document| Box::new(document) as Box<dyn Image>);
        let started = (|| {
            let mut us: [Option<Box<dyn Image>>; 2] = [None, None];
            for (slot, document) in us.iter_mut().zip(&self.playing) {
                if let Some(document) = document {
                    *slot = Some(image(document)?);
                }
            }
            let mut japanese = Vec::new();
            let mut drive = Vec::new();
            for (number, document) in &self.japanese {
                japanese.push((*number, image(document)?));
                drive.push((*number, document.reader()?));
            }
            let receiver = xem_game::japanese::read(us, japanese, cache.map(Path::to_path_buf)).map_err(|error| error.to_string())?;
            Ok::<_, String>((receiver, drive))
        })();
        Some(started.map(|reading| {
            self.reading = Some(reading);
            let japanese: Vec<u8> = self.japanese.keys().copied().collect();
            let playing: Vec<u8> = (1..=2).filter(|n| self.playing[usize::from(n - 1)].is_some()).collect();
            format!("Japanese discs {japanese:?} beside discs {playing:?}")
        }))
    }

    /// Whether a reading is under way.
    pub fn reading(&self) -> bool {
        self.reading.is_some()
    }

    /// The reading under way, once it finished.
    pub fn finished(&mut self) -> Option<Read> {
        let (receiver, _) = self.reading.as_ref()?;
        let read = match receiver.try_recv() {
            Ok(read) => read,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err("the Japanese disc reader ended without a result".into()),
        };
        let (_, drive) = self.reading.take()?;
        Some(read.map(|japanese| (japanese, drive)))
    }
}

pub struct DiscImport {
    persisted: PathBuf,
    sender: mpsc::Sender<Identified>,
    results: mpsc::Receiver<Identified>,
}

impl DiscImport {
    /// Keeps the imported documents' URIs under `files_dir`.
    pub fn new(files_dir: &std::path::Path) -> Self {
        let (sender, results) = mpsc::channel();
        Self {
            persisted: files_dir.join("imported-disc-uri"),
            sender,
            results,
        }
    }

    /// The documents imported earlier, the newest last.
    pub fn persisted(&self) -> Vec<String> {
        std::fs::read_to_string(&self.persisted)
            .unwrap_or_default()
            .lines()
            .map(|uri| uri.trim().to_string())
            .filter(|uri| !uri.is_empty())
            .collect()
    }

    /// Shows the system document picker.
    pub fn pick(&self, window: *mut SDL_Window) {
        log("disc picker opened (ACTION_OPEN_DOCUMENT)");
        // SAFETY: SDL is initialised; no filters (any type) and no default location.
        unsafe {
            SDL_ShowOpenFileDialog(
                Some(picked),
                std::ptr::null_mut(),
                window,
                std::ptr::null(),
                0,
                std::ptr::null(),
                false,
            )
        };
    }

    /// Opens `source` (a `content://` URI or a path) on this thread and
    /// identifies it on a worker.
    pub fn open(&self, source: &str) {
        let file = match open_document(source) {
            Ok(file) => file,
            Err(error) => {
                let _ = self.sender.send(Identified {
                    source: source.into(),
                    result: Err(error),
                    disc: None,
                });
                return;
            }
        };
        let sender = self.sender.clone();
        let source = source.to_string();
        std::thread::spawn(move || {
            let (result, disc) = match identify_file(file) {
                Ok((summary, disc)) => (Ok(summary), disc),
                Err(error) => (Err(error), None),
            };
            let disc = disc.map(|(number, japanese, file)| Disc {
                number,
                japanese,
                document: Document { file, source: source.clone() },
            });
            let _ = sender.send(Identified {
                source,
                result,
                disc,
            });
        });
    }

    /// Opens what the picker returned and returns finished identifications;
    /// a successfully identified document is remembered.
    pub fn poll(&mut self) -> Vec<Identified> {
        let picked = std::mem::take(&mut *PICKED.lock().unwrap());
        for uri in picked {
            log(&format!("disc picked {uri}"));
            self.open(&uri);
        }
        let done: Vec<Identified> = self.results.try_iter().collect();
        for identified in &done {
            let mut remembered = self.persisted();
            if identified.result.is_ok()
                && identified.source.starts_with("content://")
                && !remembered.contains(&identified.source)
            {
                remembered.push(identified.source.clone());
                let start = remembered.len().saturating_sub(REMEMBERED);
                match std::fs::write(&self.persisted, remembered[start..].join("\n")) {
                    Ok(()) => log(&format!("disc import remembered {}", identified.source)),
                    Err(error) => log(&format!(
                        "disc import not remembered: {}: {error}",
                        self.persisted.display()
                    )),
                }
            }
        }
        done
    }
}

/// SDL_DialogFileCallback (on Android's UI thread): reports a failed or
/// cancelled pick; a chosen document arrives through
/// [`Java_dev_xem_app_XemActivity_nativeDocumentPicked`].
unsafe extern "C" fn picked(
    _userdata: *mut c_void,
    filelist: *const *const c_char,
    _filter: c_int,
) {
    if filelist.is_null() {
        log(&format!("disc picker failed: {}", xem_host::sdl::error()));
    // SAFETY: SDL passes a NULL-terminated array.
    } else if unsafe { (*filelist).is_null() } {
        log("disc picker cancelled");
    }
}

/// `XemActivity.nativeDocumentPicked(String)`: the document the picker
/// returned, after the activity took its persistable grant. It comes from the
/// activity rather than SDL's dialog callback because Android may destroy and
/// recreate the activity (and so restart SDL_main) while the picker is shown;
/// the queue is process-wide and drained by whichever run is current.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_dev_xem_app_XemActivity_nativeDocumentPicked(
    env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    uri: jni_sys::jstring,
) {
    // SAFETY: JNI passes a valid environment and string for this call.
    let uri = unsafe {
        let chars = ((**env).v1_1.GetStringUTFChars)(env, uri, std::ptr::null_mut());
        if chars.is_null() {
            return;
        }
        let text = CStr::from_ptr(chars).to_string_lossy().into_owned();
        ((**env).v1_1.ReleaseStringUTFChars)(env, uri, chars);
        text
    };
    PICKED.lock().unwrap().push(uri);
    // Wake the main loop if it is waiting for events (a no-op before SDL_Init).
    let mut event = SDL_Event::default();
    event.r#type = SDL_EVENT_USER.0;
    // SAFETY: SDL's event queue is thread-safe.
    unsafe { SDL_PushEvent(&mut event) };
}

/// A readable file for a `content://` document (through SDL and the
/// ContentResolver) or a path.
fn open_document(source: &str) -> Result<File, String> {
    if !source.starts_with("content://") {
        return File::open(source).map_err(|error| format!("{source}: {error}"));
    }
    let uri = CString::new(source).map_err(|_| "URI with NUL".to_string())?;
    // SAFETY: SDL is initialised; the strings outlive the call.
    let stream = unsafe { SDL_IOFromFile(uri.as_ptr(), c"rb".as_ptr()) };
    if stream.is_null() {
        return Err(format!("{source}: {}", xem_host::sdl::error()));
    }
    // SAFETY: stream is live until SDL_CloseIO below.
    let fd = unsafe {
        SDL_GetNumberProperty(
            SDL_GetIOProperties(stream),
            SDL_PROP_IOSTREAM_FILE_DESCRIPTOR_NUMBER,
            -1,
        )
    };
    let file = if fd >= 0 {
        // SAFETY: the descriptor is open while the stream is; it is duplicated
        // before SDL closes it.
        unsafe { BorrowedFd::borrow_raw(fd as i32) }
            .try_clone_to_owned()
            .map(File::from)
            .map_err(|error| format!("{source}: {error}"))
    } else {
        Err(format!("{source}: SDL gave no file descriptor"))
    };
    // SAFETY: closed once; the duplicate stays open.
    unsafe { SDL_CloseIO(stream) };
    file
}

/// The identification summary, and the disc's number, whether it is the
/// Japanese release's and the file again when it is a Xenogears disc: a
/// North American one when it is Redump's dump of it, a Japanese one by its
/// boot program (`xem_disc::japanese_disc`).
fn identify_file(file: File) -> Result<(String, Option<(u8, bool, File)>), String> {
    let again = file.try_clone().map_err(|error| error.to_string())?;
    let reader = FileReadAt::new(file).map_err(|error| error.to_string())?;
    let bytes = xem_disc::ReadAt::len(&reader);
    let mut source = open_reader(reader).map_err(|error| error.to_string())?;
    let sectors = source.sector_count();
    let id = identify(&mut source).map_err(|error| error.to_string())?;
    let verified = id.disc.map(|disc| verify(source.as_mut(), disc));
    let japanese = japanese_disc(&id);
    let disc = match (&id.disc, &verified, japanese) {
        (Some(disc), Some(Ok(())), _) => format!("Xenogears disc {} ({})", disc.number(), disc.serial()),
        (Some(disc), Some(Err(error)), _) => format!("Xenogears disc {} ({}), refused: {error}", disc.number(), disc.serial()),
        (None, _, Some(number)) => format!("Japanese Xenogears disc {number} (SLPS-0116{})", number - 1),
        _ => "not a Xenogears disc".into(),
    };
    let summary = format!(
        "bytes={bytes} sectors={sectors} boot={} sha256={} disc={disc}",
        id.boot_path,
        hex(&id.sha256)
    );
    let usable = match (id.disc, verified, japanese) {
        (Some(disc), Some(Ok(())), _) => Some((disc.number(), false)),
        (None, _, Some(number)) => Some((number, true)),
        _ => None,
    };
    Ok((summary, usable.map(|(number, japanese)| (number, japanese, again))))
}
