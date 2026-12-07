//! The desktop's agent channel changes the gameplay options as the panel
//! does (docs/runtime.md, Gameplay options): `xem-desktop --control` on a
//! headless Wayland compositor (weston's headless backend, lavapipe), with
//! a fresh settings directory, gives the game random battles off in the
//! platforming areas and the original's everything else; `settings_apply`
//! changes each option through the settings service and answers its
//! revision, refuses a dwell out of range with the reason and changes
//! nothing then, and the next frames' `status` shows each value; the
//! settings file keeps the choices, so a second launch starts with them.
//! The panel's and the bindings' operations reach agents as one command
//! (docs/runtime.md, Saves and time controls): `app {request}` holds
//! rewind in field 30 until it lets go, as R held does (the game goes
//! back, then plays on), retries the pending card writes, and refuses the
//! file pickers and Recenter, each with the reason; `status` shows the
//! storage line's results (a card file that is no card, a kept BIOS image
//! that is no image).
//! Agents look around in first person (docs/runtime.md, First-person
//! inspection): `first_person` is refused outside a field; in field 30 it
//! turns the view on, the next frames' `status` shows `inspecting` and the
//! route under way stopped, `navigate` and a walk by `act` are refused, it
//! turns the view to the look asked, and turns it off.
//! Scripts take the window's picture (`--exit-after-frames N --screenshot`):
//! the run ends once its Nth frame is presented, the picture written, on a
//! display far faster than the game too.
//! A GPU device lost while a frame is drawn (`lose_device`) is replaced:
//! the run presents its frames to the last on a new device and ends well.
//! A disc the game does not play ends the start with exit status 2, saying
//! what it is (synthetic images: no user disc needed).
//! Local only: it needs the user's disc 1, a game module build and weston
//! and lavapipe (nix/runtime's shell).
//!
//!     XEM_DISC1=<disc 1 image> cargo test --release -p xem-desktop --test control

#![cfg(all(has_game_module, not(debug_assertions)))]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

fn disc() -> Option<PathBuf> {
    let path = std::env::var_os("XEM_DISC1")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../discs/Xenogears disc 1.chd"));
    path.exists().then_some(path)
}

/// Weston's headless compositor in a runtime directory of its own (one a
/// test, `name`), and the desktop's configuration and cards beside it; both
/// stop when dropped.
struct Display {
    root: PathBuf,
    weston: Child,
}

impl Display {
    /// A display of its own for the test `name`.
    fn start(name: &str, lavapipe: &str) -> Display {
        Display::with_options(name, lavapipe, &[])
    }

    /// A display of its own for the test `name`, with weston's further
    /// `options`.
    fn with_options(name: &str, lavapipe: &str, options: &[&str]) -> Display {
        let root = std::env::temp_dir().join(format!("xem-desktop-control-{name}-{}", std::process::id()));
        std::fs::create_dir_all(root.join("run")).expect("a runtime directory");
        let weston = Command::new("weston")
            .args(["--backend=headless", "--renderer=pixman", "--width=1280", "--height=800", "--socket=wl-xem", "--idle-time=0"])
            .args(options)
            .env("XDG_RUNTIME_DIR", root.join("run"))
            .env("VK_ICD_FILENAMES", lavapipe)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("weston starts");
        let display = Display { root, weston };
        let began = Instant::now();
        while !display.root.join("run/wl-xem").exists() {
            assert!(began.elapsed() < Duration::from_secs(20), "weston's socket never came");
            std::thread::sleep(Duration::from_millis(50));
        }
        display
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        let _ = self.weston.kill();
        let _ = self.weston.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// `xem-desktop --disc DISC` on the display, its settings and cards in the
/// display's directory.
fn desktop(display: &Display, disc: &Path, lavapipe: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xem-desktop"));
    command
        .arg("--disc").arg(disc)
        .arg("--cards").arg(display.root.join("cards"))
        .env("XDG_RUNTIME_DIR", display.root.join("run"))
        .env("WAYLAND_DISPLAY", "wl-xem")
        .env("SDL_VIDEODRIVER", "wayland")
        .env("SDL_AUDIO_DRIVER", "dummy")
        .env("VK_ICD_FILENAMES", lavapipe)
        .env("XEM_DATA_DIR", display.root.join("config/xenogears-ex-machina"));
    command
}

/// `xem-desktop --disc DISC --control` on the display ([`desktop`]);
/// stopped when dropped.
struct Desktop {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Desktop {
    fn launch(display: &Display, disc: &Path, lavapipe: &str) -> Desktop {
        Desktop::spawn(desktop(display, disc, lavapipe).stderr(Stdio::null()))
    }

    /// `command --control`, its stdin and stdout the channel.
    fn spawn(command: &mut Command) -> Desktop {
        let mut child = command
            .arg("--control")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("xem-desktop starts");
        let input = child.stdin.take().expect("stdin");
        let output = BufReader::new(child.stdout.take().expect("stdout"));
        Desktop { child, input, output }
    }

    fn send(&mut self, command: Value) -> Value {
        writeln!(self.input, "{command}").expect("a command line");
        self.input.flush().expect("sent");
        let mut line = String::new();
        self.output.read_line(&mut line).expect("a reply line");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{command} -> {line:?}: {e}"))
    }

    /// The game's status once it has run `frames` frames past `since`.
    fn status_after(&mut self, since: u64, frames: u64) -> Value {
        let began = Instant::now();
        loop {
            let status = self.send(json!({"cmd": "status"}));
            if status["frames"].as_u64().is_some_and(|f| f >= since + frames) {
                return status;
            }
            assert!(began.elapsed() < Duration::from_secs(60), "the game ran no frames: {status}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The session's gameplay controls in a `status`.
fn gameplay(status: &Value) -> [Value; 6] {
    ["random_battles_off", "half_encounters", "text_speed", "auto_advance", "movie_skip", "fast_disc"].map(|key| status[key].clone())
}

#[test]
fn agents_change_the_gameplay_options_on_the_desktops_control_channel_and_the_next_frames_show_them() {
    let Some(disc) = disc() else {
        eprintln!("skipping: no disc 1 (set XEM_DISC1)");
        return;
    };
    let (Ok(lavapipe), true) = (std::env::var("XEM_LAVAPIPE_ICD"), Command::new("weston").arg("--version").output().is_ok()) else {
        eprintln!("skipping: no weston or lavapipe (run in nix/runtime's shell)");
        return;
    };
    let display = Display::start("gameplay", &lavapipe);
    let maps = json!(xem_settings::Settings::default().random_battles_off());
    let chosen = [json!([]), json!(true), json!(255), json!(90), json!(true), json!(true)];
    {
        let mut desktop = Desktop::launch(&display, &disc, &lavapipe);
        let fresh = desktop.status_after(0, 10);
        assert_eq!(gameplay(&fresh), [maps.clone(), json!(false), json!(0), json!(0), json!(false), json!(false)], "a fresh settings directory: the defaults");
        let settings = desktop.send(json!({"cmd": "settings"}));
        assert_eq!((&settings["random_battles"], &settings["encounter_rate"], &settings["text_speed"]), (&json!("NotWhilePlatforming"), &json!("Original"), &json!("Original")));
        for (n, change) in [json!({"RandomBattles": "Original"}), json!({"EncounterRate": "Half"}), json!({"TextSpeed": "Instant"}),
            json!({"AutoAdvance": {"enabled": true, "dwell": 90}}), json!({"MovieSkip": true}), json!({"FastDisc": true})].into_iter().enumerate() {
            let ack = desktop.send(json!({"cmd": "settings_apply", "change": change}));
            assert_eq!(ack["revision"], json!(n + 1), "{change} -> {ack}");
        }
        let refused = desktop.send(json!({"cmd": "settings_apply", "change": {"AutoAdvance": {"enabled": true, "dwell": 5}}}));
        assert!(refused["error"].as_str().is_some_and(|e| e.contains("auto-advance dwell must be 30–600")), "{refused}");
        let applied = desktop.send(json!({"cmd": "status"}))["frames"].as_u64().expect("frames");
        let status = desktop.status_after(applied, 3);
        assert_eq!(gameplay(&status), chosen, "the next frames' status shows each choice");
        assert_eq!(desktop.send(json!({"cmd": "settings"}))["auto_advance"], json!({"enabled": true, "dwell": 90}), "the refused dwell changed nothing");
    }
    // The desktop saved them: a second launch starts with the choices.
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(display.root.join("config/xenogears-ex-machina/settings.json")).expect("the settings file"))
        .expect("JSON");
    assert_eq!((&saved["random_battles"], &saved["movie_skip"], &saved["fast_disc"]), (&json!("Original"), &json!(true), &json!(true)));
    let mut again = Desktop::launch(&display, &disc, &lavapipe);
    assert_eq!(gameplay(&again.status_after(0, 10)), chosen, "kept for the next launch");
}

#[test]
fn agents_hold_rewind_retry_card_writes_and_read_the_storage_line_through_the_desktops_app_command() {
    let Some(disc) = disc() else {
        eprintln!("skipping: no disc 1 (set XEM_DISC1)");
        return;
    };
    let (Ok(lavapipe), true) = (std::env::var("XEM_LAVAPIPE_ICD"), Command::new("weston").arg("--version").output().is_ok()) else {
        eprintln!("skipping: no weston or lavapipe (run in nix/runtime's shell)");
        return;
    };
    let display = Display::start("app", &lavapipe);
    // Card 1's file is no card, and the BIOS image Import BIOS kept is no
    // image: the boot leaves both unused and says why. No focus pause, so
    // the field plays whatever focus the headless compositor gives.
    std::fs::create_dir_all(display.root.join("cards")).unwrap();
    std::fs::write(display.root.join("cards/card1.mcd"), b"not a card").unwrap();
    let config = display.root.join("config/xenogears-ex-machina");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("bios.bin"), [0u8; 3]).unwrap();
    std::fs::write(config.join("settings.json"), r#"{"pause_on_focus_loss": false}"#).unwrap();
    let mut desktop = Desktop::launch(&display, &disc, &lavapipe);
    let storage = desktop.status_after(0, 10)["storage"].clone();
    assert_eq!(storage["pending_writes"], 0, "{storage}");
    assert!(storage["errors"][0].as_str().is_some_and(|e| e.starts_with("memory card 1: expected a raw 128 KiB image")), "{storage}");
    assert!(storage["kanji_font_notice"].as_str().is_some_and(|n| n.contains("bios.bin not used") && n.ends_with("not 3 bytes; save titles use the substitute glyphs.")),
        "{storage}");

    // Field 30, played five seconds: its rewind history (the window's
    // settings keep one). Held from the agent, rewind goes back a state
    // every 250 ms as a held R does; let go, the game plays on.
    let entered = desktop.send(json!({"cmd": "enter_field", "map": 30}));
    let at = entered["status"]["frames"].as_u64().unwrap_or_else(|| panic!("{entered}"));
    let ahead = desktop.status_after(at, 300)["frames"].as_u64().unwrap();
    assert_eq!(desktop.send(json!({"cmd": "app", "request": {"Rewind": true}})), json!({"ok": true, "message": "Rewinding while held."}));
    let began = Instant::now();
    let back = loop {
        let frames = desktop.send(json!({"cmd": "status"}))["frames"].as_u64().unwrap();
        if frames + 120 < ahead {
            break frames;
        }
        assert!(began.elapsed() < Duration::from_secs(30), "the held rewind went from frame {ahead} only to {frames}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(desktop.send(json!({"cmd": "app", "request": {"Rewind": false}})), json!({"ok": true, "message": "Rewind released."}));
    let released = desktop.send(json!({"cmd": "status"}))["frames"].as_u64().unwrap();
    assert!(released <= back + 2 * xem_core::rewind::REWIND_PLAY_BLANKS, "it went on rewinding past frame {back}: {released}");
    let on = desktop.status_after(released, 60)["frames"].as_u64().unwrap();
    eprintln!("held rewind from frame {ahead} back to {released}, then on to {on}");

    // Retried, the card writes the boot met are done (card 1 stays unused).
    assert_eq!(desktop.send(json!({"cmd": "app", "request": {"Action": "RetryStorage"}})), json!({"ok": true, "message": "Pending card writes completed."}));
    let storage = desktop.send(json!({"cmd": "status"}))["storage"].clone();
    assert_eq!((&storage["pending_writes"], &storage["errors"]), (&json!(0), &json!([])), "{storage}");
    // A file picker is the player's (agents name the file), and only a
    // headset recentres.
    let picker = desktop.send(json!({"cmd": "app", "request": {"Action": "ExportState"}}));
    assert!(picker["error"].as_str().is_some_and(|e| e.starts_with("ExportState opens a file picker")), "{picker}");
    assert_eq!(desktop.send(json!({"cmd": "app", "request": {"Action": "Recenter"}})), json!({"error": "Recentering places a headset's view; play in a headset to use it."}));
}

#[test]
fn agents_turn_first_person_on_turn_it_and_turn_it_off_on_the_desktops_control_channel() {
    let Some(disc) = disc() else {
        eprintln!("skipping: no disc 1 (set XEM_DISC1)");
        return;
    };
    let (Ok(lavapipe), true) = (std::env::var("XEM_LAVAPIPE_ICD"), Command::new("weston").arg("--version").output().is_ok()) else {
        eprintln!("skipping: no weston or lavapipe (run in nix/runtime's shell)");
        return;
    };
    let display = Display::start("first-person", &lavapipe);
    let mut desktop = Desktop::launch(&display, &disc, &lavapipe);
    desktop.status_after(0, 10);
    let refused = desktop.send(json!({"cmd": "first_person", "on": true}));
    assert!(refused["error"].as_str().is_some_and(|e| e.contains("field")), "the title is no field: {refused}");
    assert!(desktop.send(json!({"cmd": "first_person", "enabled": true}))["error"].is_string(), "an unknown field is refused");
    assert!(desktop.send(json!({"cmd": "enter_field", "map": 30})).get("error").is_none());
    let began = Instant::now();
    while desktop.send(json!({"cmd": "context"}))["kind"] != "walk" {
        assert!(began.elapsed() < Duration::from_secs(120), "field 30 never let the player walk");
        std::thread::sleep(Duration::from_millis(100));
    }
    let route = desktop.send(json!({"cmd": "navigate", "to": [-80.0, -90.0]}));
    assert!(route.get("error").is_none(), "{route}");
    let on = desktop.send(json!({"cmd": "first_person", "on": true}));
    assert_eq!(on, json!({"first_person": true, "look": {"yaw": 0.0, "pitch": 0.0}}), "it looks along the camera's heading");
    let since = desktop.send(json!({"cmd": "status"}))["frames"].as_u64().expect("frames");
    let status = desktop.status_after(since, 2);
    assert_eq!(status["inspecting"], true, "the next frames give the session the view: {status}");
    assert_eq!((&status["assist"], &status["assist_outcome"]), (&json!(null), &json!("stopped")), "the route under way stopped");
    for command in [json!({"cmd": "navigate", "to": [-80.0, -90.0]}), json!({"cmd": "act", "actions": ["Up"], "frames": 30})] {
        let reply = desktop.send(command.clone());
        assert!(reply["error"].as_str().is_some_and(|e| e.starts_with("first-person inspection keeps the character")), "{command} -> {reply}");
    }
    let turned = desktop.send(json!({"cmd": "first_person", "yaw": 30, "pitch": -10}));
    assert_eq!(turned, json!({"first_person": true, "look": {"yaw": 30.0, "pitch": -10.0}}), "turned to the look asked");
    let off = desktop.send(json!({"cmd": "first_person", "on": false}));
    assert_eq!(off, json!({"first_person": false, "look": null}));
    let since = desktop.send(json!({"cmd": "status"}))["frames"].as_u64().expect("frames");
    assert_eq!(desktop.status_after(since, 2)["inspecting"], false, "and the session has it off");
}

/// `--exit-after-frames N --screenshot` ends the run once its Nth frame is
/// presented, the picture written. The default presentation is game-paced:
/// it shows a frame only when the game drew one, which on a display faster
/// than the game (weston here at 1000 Hz) is one refresh in many, so the
/// last frame is presented whatever the game drew. The run once ended on a
/// refresh with nothing new, without its picture.
#[test]
fn the_desktops_screenshot_is_taken_however_fast_the_display_refreshes() {
    let Some(disc) = disc() else {
        eprintln!("skipping: no disc 1 (set XEM_DISC1)");
        return;
    };
    let (Ok(lavapipe), true) = (std::env::var("XEM_LAVAPIPE_ICD"), Command::new("weston").arg("--version").output().is_ok()) else {
        eprintln!("skipping: no weston or lavapipe (run in nix/runtime's shell)");
        return;
    };
    let display = Display::with_options("screenshot", &lavapipe, &["--refresh-rate=1000000"]);
    for frames in 40..45 {
        let picture = display.root.join(format!("{frames}.png"));
        let status = desktop(&display, &disc, &lavapipe)
            .arg("--exit-after-frames").arg(frames.to_string())
            .arg("--screenshot").arg(&picture)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("xem-desktop runs");
        assert!(status.success(), "{frames} frames: {status}");
        assert!(picture.is_file(), "{frames} frames: the run ended without its picture");
    }
}

/// The GPU device can go as the game plays (a driver reset or update, a GPU
/// hang): a Windows desktop closed after 614 s, panicking as it dropped its
/// surface (issue #116), its device lost while a frame was drawn, which
/// left that frame acquired (gfx-rs/wgpu#9277). Taken the same way
/// (`lose_device`), the device is replaced: the window draws on a new one
/// and the game plays on, the run presenting its frames to the last, its
/// picture written, and ending well.
#[test]
fn the_desktop_draws_on_a_new_device_when_its_gpu_device_is_lost() {
    let Some(disc) = disc() else {
        eprintln!("skipping: no disc 1 (set XEM_DISC1)");
        return;
    };
    let (Ok(lavapipe), true) = (std::env::var("XEM_LAVAPIPE_ICD"), Command::new("weston").arg("--version").output().is_ok()) else {
        eprintln!("skipping: no weston or lavapipe (run in nix/runtime's shell)");
        return;
    };
    let display = Display::start("device-loss", &lavapipe);
    let picture = display.root.join("after.png");
    let mut desktop = Desktop::spawn(
        desktop(&display, &disc, &lavapipe)
            .arg("--exit-after-frames").arg("240")
            .arg("--screenshot").arg(&picture)
            .stderr(Stdio::piped()),
    );
    desktop.status_after(0, 30);
    assert!(desktop.send(json!({"cmd": "lose_device"}))["status"].is_string());
    let began = Instant::now();
    let status = loop {
        if let Some(status) = desktop.child.try_wait().expect("the run's status") {
            break status;
        }
        assert!(began.elapsed() < Duration::from_secs(120), "the run presented no more frames after the device was lost");
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut log = String::new();
    std::io::Read::read_to_string(&mut desktop.child.stderr.take().expect("stderr"), &mut log).expect("the run's log");
    assert!(status.success(), "{status}: {log}");
    assert!(log.contains("the GPU device was lost"), "the device was lost and replaced: {log}");
    assert!(picture.is_file(), "the run ended without its picture: {log}");
}

/// A raw MODE2/2352 image whose SYSTEM.CNF boots `program`, four bytes of no
/// game: its volume descriptor at sector 16, the root directory at 18,
/// SYSTEM.CNF at 19 and the program at 20.
fn image_booting(program: &str) -> Vec<u8> {
    use xem_disc::sector::{FORM1_DATA_SIZE, Subheader, build_mode2_sector, submode};
    fn record(name: &[u8], lba: u32, size: u32, directory: bool) -> Vec<u8> {
        let mut record = vec![0u8; 33 + name.len() + (name.len() + 1) % 2];
        record[0] = record.len() as u8;
        record[2..6].copy_from_slice(&lba.to_le_bytes());
        record[10..14].copy_from_slice(&size.to_le_bytes());
        record[25] = if directory { 2 } else { 0 };
        record[32] = name.len() as u8;
        record[33..33 + name.len()].copy_from_slice(name);
        record
    }
    let cnf = format!("BOOT = cdrom:\\{program};1\r\n");
    let mut data = vec![[0u8; FORM1_DATA_SIZE]; 21];
    data[16][..6].copy_from_slice(b"\x01CD001");
    data[16][156..190].copy_from_slice(&record(&[0], 18, 2048, true));
    let root = [
        record(&[0], 18, 2048, true),
        record(&[1], 18, 2048, true),
        record(b"SYSTEM.CNF;1", 19, cnf.len() as u32, false),
        record(format!("{program};1").as_bytes(), 20, 4, false),
    ]
    .concat();
    data[18][..root.len()].copy_from_slice(&root);
    data[19][..cnf.len()].copy_from_slice(cnf.as_bytes());
    data[20][..4].copy_from_slice(b"none");
    let subheader = Subheader { file: 0, channel: 0, submode: submode::DATA, coding: 0 };
    data.iter().enumerate().flat_map(|(lba, data)| build_mode2_sector(lba as u32, subheader, data)).collect()
}

/// Players' RecompLauncher closed the desktop "with code 1" at once
/// (issues #118 and #119): their Disc 1 was not one the game plays. Such a
/// disc ends the start with exit status 2, which RecompLauncher explains
/// to its player (packaging/recomplauncher.json's exit_codes), the log
/// naming the image and saying what it is: a North American disc whose
/// boot program a patch changed, or another disc. An image that is not
/// there is no such verdict: it ends the start with 1.
#[test]
fn a_disc_the_game_does_not_play_ends_the_start_with_status_2_saying_what_it_is() {
    let (Ok(lavapipe), true) = (std::env::var("XEM_LAVAPIPE_ICD"), Command::new("weston").arg("--version").output().is_ok()) else {
        eprintln!("skipping: no weston or lavapipe (run in nix/runtime's shell)");
        return;
    };
    let display = Display::start("refused", &lavapipe);
    let start = |disc: &Path| {
        let mut child = desktop(&display, disc, &lavapipe).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().expect("xem-desktop starts");
        let mut stderr = child.stderr.take().expect("stderr");
        let log = std::thread::spawn(move || {
            let mut log = String::new();
            std::io::Read::read_to_string(&mut stderr, &mut log).expect("the run's log");
            log
        });
        let began = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().expect("the run's status") {
                break status;
            }
            if began.elapsed() > Duration::from_secs(60) {
                let _ = child.kill();
                panic!("{} started the game", disc.display());
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        (status.code(), log.join().expect("the run's log"))
    };
    for (program, says) in [
        ("SLUS_006.64", "Xenogears (USA) disc 1 changed from the release: its boot program SLUS_006.64;1 has SHA-256"),
        ("SLUS_999.99", "not Xenogears (USA) disc 1 or 2 (SLUS-00664, SLUS-00669): its boot program is SLUS_999.99;1"),
    ] {
        let image = display.root.join(format!("{program}.bin"));
        std::fs::write(&image, image_booting(program)).expect("the image written");
        let (code, log) = start(&image);
        assert_eq!(code, Some(2), "{log}");
        assert!(log.contains(&format!("xem-desktop: {}: {says}", image.display())), "{log}");
    }
    let (code, log) = start(&display.root.join("gone.chd"));
    assert_eq!(code, Some(1), "an image that is not there: {log}");
}
