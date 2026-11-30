use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static SERIAL: AtomicU64 = AtomicU64::new(0);

/// RecompLauncher's data folder, its `{data}`: `recompdata` in the game's
/// folder. The launcher makes it before every start and passes it as
/// RECOMPLAUNCHER_DATA, and as XEM_DATA_DIR from `recomplauncher.json`.
const LAUNCHER_DATA: &str = "recompdata";

/// Portable application data belongs beside the downloaded executable, never
/// inside an AppImage mount or a macOS application bundle, and in
/// RecompLauncher's data folder when the launcher made one there: a start
/// that bypasses the launcher (a desktop shortcut it made, or the program
/// started by hand) keeps to the same files. XEM_DATA_DIR is an explicit
/// override for development, tests and read-only installations, and how the
/// launcher passes its folder: on Linux it runs the AppImage unpacked, where
/// beside the executable is inside the release's own files.
pub fn application_directory() -> io::Result<PathBuf> {
    if let Some(path) = std::env::var_os("XEM_DATA_DIR").filter(|p| !p.is_empty()) {
        return std::path::absolute(PathBuf::from(path));
    }
    let executable = if cfg!(target_os = "linux") {
        std::env::var_os("APPIMAGE").filter(|p| !p.is_empty()).map(PathBuf::from)
    } else { None };
    directory_for_executable(&executable.unwrap_or(std::env::current_exe()?))
}

fn directory_for_executable(executable: &Path) -> io::Result<PathBuf> {
    let executable = std::path::absolute(executable)?;
    let bundle = executable.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"));
    let folder = bundle.unwrap_or(&executable).parent().map(PathBuf::from)
        .ok_or_else(|| io::Error::other("the executable has no parent directory"))?;
    let launcher = folder.join(LAUNCHER_DATA);
    Ok(if launcher.is_dir() { launcher } else { folder })
}

/// What RecompLauncher's data folder takes in from an earlier one: the
/// settings, an imported BIOS (`xem_game::storage::BIOS_FILE`), the
/// RetroAchievements sign-in (`xem_achievements::ACCOUNT_FILE`), the memory
/// cards and the save states. Not `discs`: the launcher passes the player's
/// own image, and xem-desktop finds one the game moved in the `discs` beside
/// its old path. Not `cache` either, which is made again.
const MOVED_IN: [&str; 5] = ["settings.json", "bios.bin", "retroachievements.json", "cards", "saves"];

/// In RecompLauncher's data folder once `move_in` is done.
const MOVED_IN_MARKER: &str = ".moved-in";

/// When the game uses RecompLauncher's data folder, what an earlier release
/// kept elsewhere moves in on the first start (`move_in`).
pub fn move_into_launcher_data() -> Result<(), String> {
    // A folder that can't be found is reported where it's used.
    let Ok(data) = application_directory() else { return Ok(()) };
    if data.file_name() != Some(std::ffi::OsStr::new(LAUNCHER_DATA)) {
        return Ok(());
    }
    data.parent().map_or(Ok(()), |install| move_in(&data, install))
}

/// Moves into `data`, once, what an earlier release kept in the game's folder
/// `install` (beside the executable, the AppImage or the `.app`), or on Linux
/// beside the executable of a release the launcher unpacked there, which it
/// runs without APPIMAGE. Each item comes from the first of those folders
/// that holds it (the unpacked releases, newest first, then `install`), and
/// goes only where `data` holds nothing, except the settings, which replace
/// the ones the launcher wrote for this start. Moves are renames. A marker
/// says they're done; what can't move stays, and the next start tries again.
fn move_in(data: &Path, install: &Path) -> Result<(), String> {
    let marker = data.join(MOVED_IN_MARKER);
    if marker.exists() {
        return Ok(());
    }
    let earlier = earlier_folders(install).map_err(|e| format!("{}: {e}", install.display()))?;
    std::fs::create_dir_all(data).map_err(|e| format!("{}: {e}", data.display()))?;
    let mut problems = Vec::new();
    for name in MOVED_IN {
        let to = data.join(name);
        if name != "settings.json" && holds(&to) {
            continue;
        }
        let Some(from) = earlier.iter().map(|folder| folder.join(name)).find(|from| holds(from)) else { continue };
        // An empty folder in the way (the game or the launcher made it) goes first.
        let _ = std::fs::remove_dir(&to);
        match std::fs::rename(&from, &to) {
            // Another start moved it a moment ago.
            Err(error) if error.kind() != io::ErrorKind::NotFound => problems.push(format!("{}: {error}", from.display())),
            _ => {}
        }
    }
    if !problems.is_empty() {
        return Err(format!("not moved into {}: {}", data.display(), problems.join("; ")));
    }
    replace(&marker, b"").map_err(|e| format!("{}: {e}", marker.display()))
}

/// The folders an earlier release kept its data in: on Linux, beside the
/// executable of each release unpacked in `install`
/// (`nix/store/<hash>-xem-v<version>/libexec`), newest first; then `install`.
fn earlier_folders(install: &Path) -> io::Result<Vec<PathBuf>> {
    let mut releases: Vec<(Vec<u32>, PathBuf)> = Vec::new();
    if cfg!(target_os = "linux") {
        match std::fs::read_dir(install.join("nix/store")) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            entries => for entry in entries? {
                let entry = entry?;
                let name = entry.file_name();
                let version = name.to_str().and_then(|name| name.split_once("-xem-v"))
                    .and_then(|(_, version)| version.split('.').map(|n| n.parse().ok()).collect::<Option<Vec<u32>>>());
                if let Some(version) = version {
                    releases.push((version, entry.path().join("libexec")));
                }
            },
        }
    }
    releases.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(releases.into_iter().map(|(_, folder)| folder).chain([install.to_path_buf()]).collect())
}

/// Whether `path` holds something: a file or a link, or a folder with anything in it.
fn holds(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_some()),
        Ok(_) => true,
        Err(_) => false,
    }
}

/// Write, sync, replace, and sync the containing directory before acknowledging.
/// The previous file survives a failed write; temporary files are never loaded.
pub fn replace(path: &Path, data: &[u8]) -> io::Result<()> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path.file_name().ok_or_else(|| io::Error::other("missing file name"))?.to_string_lossy();
    let partial = dir.join(format!(".{name}.{}.{}.partial", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed)));
    let result = (|| {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&partial)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&partial, path)?;
        #[cfg(unix)]
        std::fs::File::open(dir)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() { let _ = std::fs::remove_file(&partial); }
    result
}

pub fn read(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    std::fs::File::open(path)?.take(limit as u64 + 1).read_to_end(&mut out)?;
    if out.len() > limit { return Err(io::Error::other("file exceeds size limit")); }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_paths_follow_the_executable_or_application_bundle() {
        let root = std::env::temp_dir().join("Xenogears installation");
        assert_eq!(directory_for_executable(&root.join("Xenogears.AppImage")).unwrap(), root);
        assert_eq!(directory_for_executable(&root.join("xem-desktop.exe")).unwrap(), root);
        assert_eq!(directory_for_executable(&root.join("Xenogears.app/Contents/MacOS/xem-desktop")).unwrap(), root);
    }
    #[test]
    fn durable_replacement_ignores_interrupted_files_and_bounds_reads() {
        let dir = std::env::temp_dir().join(format!("xem-storage-{}", std::process::id()));
        let path = dir.join("state.xem");
        replace(&path, b"first").unwrap();
        std::fs::write(dir.join("state.xem.partial"), b"unfinished").unwrap();
        assert_eq!(read(&path, 5).unwrap(), b"first");
        replace(&path, b"second").unwrap();
        assert_eq!(read(&path, 6).unwrap(), b"second");
        assert!(read(&path, 5).is_err());
        assert!(replace(&dir, b"cannot replace a directory").is_err());
        assert_eq!(read(&path, 6).unwrap(), b"second");
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn game_folder(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("xem-storage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    fn put(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn text(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn a_launcher_data_folder_beside_the_executable_is_used() {
        let game = game_folder("found");
        let programs = ["xem-desktop.exe", "Xenogears.AppImage", "Xenogears.app/Contents/MacOS/xem-desktop"];
        for program in programs {
            assert_eq!(directory_for_executable(&game.join(program)).unwrap(), game);
        }
        std::fs::create_dir_all(game.join("recompdata")).unwrap();
        for program in programs {
            assert_eq!(directory_for_executable(&game.join(program)).unwrap(), game.join("recompdata"));
        }
        std::fs::remove_dir_all(game).unwrap();
    }

    #[test]
    fn an_earlier_releases_data_moves_into_the_launcher_folder_once() {
        let game = game_folder("launcher");
        let data = game.join("recompdata");
        let moved = [("settings.json", "player"), ("bios.bin", "bios"), ("retroachievements.json", "account"),
            ("cards/card1.mcd", "card"), ("saves/state.xemstate", "state")];
        for (name, contents) in moved.iter().chain(&[("discs/Disc 1.chd", "disc"), ("cache/japanese/tracks", "cache")]) {
            put(&game.join(name), contents);
        }
        // What the launcher writes and makes before the start.
        put(&data.join("settings.json"), "launcher");
        std::fs::create_dir_all(data.join("cards")).unwrap();
        move_in(&data, &game).unwrap();
        for (name, contents) in moved {
            assert_eq!(text(&data.join(name)), contents);
            assert!(!game.join(name).exists());
        }
        assert!(!data.join("discs").exists() && !data.join("cache").exists());
        assert_eq!(text(&game.join("discs/Disc 1.chd")), "disc");
        assert!(data.join(MOVED_IN_MARKER).exists());
        // Once that's done, what the game's folder holds again stays there.
        put(&game.join("settings.json"), "started beside the executable");
        put(&game.join("saves/state.xemstate"), "older state");
        move_in(&data, &game).unwrap();
        assert_eq!(text(&data.join("settings.json")), "player");
        assert_eq!(text(&data.join("saves/state.xemstate")), "state");
        assert_eq!(text(&game.join("settings.json")), "started beside the executable");
        std::fs::remove_dir_all(game).unwrap();
    }

    #[test]
    fn the_launcher_folder_keeps_what_it_holds() {
        let game = game_folder("kept");
        let data = game.join("recompdata");
        // What the launcher put there before the first start: its settings and a cloud save.
        put(&data.join("settings.json"), "launcher");
        put(&data.join("cards/card1.mcd"), "cloud card");
        put(&data.join("bios.bin"), "imported under the launcher");
        for (name, contents) in [("settings.json", "player"), ("cards/card1.mcd", "earlier card"),
            ("bios.bin", "earlier BIOS"), ("saves/state.xemstate", "state")] {
            put(&game.join(name), contents);
        }
        move_in(&data, &game).unwrap();
        assert_eq!(text(&data.join("settings.json")), "player");
        assert_eq!(text(&data.join("cards/card1.mcd")), "cloud card");
        assert_eq!(text(&data.join("bios.bin")), "imported under the launcher");
        assert_eq!(text(&data.join("saves/state.xemstate")), "state");
        assert_eq!(text(&game.join("cards/card1.mcd")), "earlier card");
        assert_eq!(text(&game.join("bios.bin")), "earlier BIOS");
        std::fs::remove_dir_all(game).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn what_cant_move_is_tried_again_on_the_next_start() {
        use std::os::unix::fs::PermissionsExt;
        let game = game_folder("again");
        let data = game.join("recompdata");
        put(&game.join("cards/card1.mcd"), "card");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o555)).unwrap();
        // Unless the tests run as root, which writes there anyway.
        if std::fs::write(data.join("probe"), "").is_err() {
            assert!(move_in(&data, &game).is_err());
            assert!(!data.join(MOVED_IN_MARKER).exists());
            assert_eq!(text(&game.join("cards/card1.mcd")), "card");
        }
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o755)).unwrap();
        move_in(&data, &game).unwrap();
        assert_eq!(text(&data.join("cards/card1.mcd")), "card");
        assert!(data.join(MOVED_IN_MARKER).exists());
        std::fs::remove_dir_all(game).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_the_newest_unpacked_release_comes_first_then_the_game_folder() {
        let game = game_folder("unpacked");
        let data = game.join("recompdata");
        let store = game.join("nix/store");
        put(&store.join("aaaa-xem-v1.9/libexec/cards/card1.mcd"), "1.9");
        put(&store.join("bbbb-xem-v1.22/libexec/cards/card1.mcd"), "1.22");
        std::fs::create_dir_all(store.join("cccc-xem-v1.23/libexec/cards")).unwrap();
        std::fs::create_dir_all(store.join("dddd-xem-release-input")).unwrap();
        put(&store.join("bbbb-xem-v1.22/libexec/settings.json"), "1.22");
        put(&game.join("cards/card1.mcd"), "beside the AppImage");
        put(&game.join("saves/state.xemstate"), "state");
        // The launcher's copy, from when the manifest named it.
        put(&game.join("settings.json"), "launcher");
        let releases = ["cccc-xem-v1.23", "bbbb-xem-v1.22", "aaaa-xem-v1.9"].map(|name| store.join(name).join("libexec"));
        assert_eq!(earlier_folders(&game).unwrap(), releases.iter().cloned().chain([game.clone()]).collect::<Vec<_>>());
        move_in(&data, &game).unwrap();
        assert_eq!(text(&data.join("cards/card1.mcd")), "1.22");
        assert_eq!(text(&data.join("settings.json")), "1.22");
        assert_eq!(text(&data.join("saves/state.xemstate")), "state");
        assert_eq!(text(&game.join("cards/card1.mcd")), "beside the AppImage");
        assert_eq!(text(&store.join("aaaa-xem-v1.9/libexec/cards/card1.mcd")), "1.9");
        // The launcher's old copy never replaces them later.
        move_in(&data, &game).unwrap();
        assert_eq!(text(&data.join("settings.json")), "1.22");
        assert_eq!(text(&game.join("settings.json")), "launcher");
        std::fs::remove_dir_all(game).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_moves_as_it_is() {
        let game = game_folder("link");
        let data = game.join("recompdata");
        let target = game.join("moved away/SCPH1001.BIN");
        put(&game.join("cards/card1.mcd"), "card");
        std::os::unix::fs::symlink(&target, game.join("bios.bin")).unwrap();
        move_in(&data, &game).unwrap();
        assert_eq!(std::fs::read_link(data.join("bios.bin")).unwrap(), target);
        assert_eq!(text(&data.join("cards/card1.mcd")), "card");
        std::fs::remove_dir_all(game).unwrap();
    }
}
