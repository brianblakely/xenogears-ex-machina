//! The settings panel through the custom platform, on the same device as the
//! scene. Run on lavapipe: `VK_ICD_FILENAMES=$XEM_LAVAPIPE_ICD`.

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use xem_render::{Gpu, SceneRenderer, ViewTarget, Viewport, demo_camera, read_rgba8, wgpu};
use xem_settings::{MemoryStore, SettingsService};
use xem_ui::{LogicalPosition, PointerEventButton, SettingsUi, SharedGpu, WindowEvent};

fn click(ui: &SettingsUi, position: LogicalPosition) {
    ui.dispatch(WindowEvent::PointerMoved { position });
    ui.dispatch(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    ui.dispatch(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
}

/// A click at the middle of `element`.
fn press(ui: &SettingsUi, element: &ElementHandle) {
    let (at, size) = (element.absolute_position(), element.size());
    click(ui, LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0));
}

fn key(ui: &SettingsUi, key: xem_ui::Key) {
    ui.dispatch(WindowEvent::KeyPressed { text: key.into() });
    ui.dispatch(WindowEvent::KeyReleased { text: key.into() });
}

fn element(ui: &SettingsUi, label: &str, role: AccessibleRole) -> ElementHandle {
    ElementHandle::find_by_accessible_label(ui.component(), label)
        .find(|element| element.accessible_role() == Some(role))
        .unwrap_or_else(|| panic!("no {role:?} labelled {label:?}"))
}

/// The section list's tab `label` brought into view (its middle inside
/// the list, where a click on it lands) by a mouse's wheel over the list,
/// as a player brings one in where the sections do not all fit (a strip
/// turns sideways under it).
fn reveal(ui: &mut SettingsUi, label: &str) {
    const TABS: [&str; 10] = ["Audio", "Graphics", "Controls", "Shortcuts", "Time", "Saves", "Gameplay", "Achievements", "Debug", "About"];
    let shown = |ui: &SettingsUi, label: &str| {
        ElementHandle::find_by_accessible_label(ui.component(), label).find(|e| e.accessible_role() == Some(AccessibleRole::Tab))
    };
    let list = element(ui, "Settings sections", AccessibleRole::TabList);
    let (start, size) = (list.absolute_position(), list.size());
    let strip = size.width > size.height;
    let index = |label: &str| TABS.iter().position(|tab| *tab == label).unwrap();
    for _ in 0..100 {
        // Towards the tab: back where it lies before the list's middle (or
        // before the tabs in view), on where after.
        let back = match shown(ui, label) {
            Some(tab) => {
                let (at, extent) = (tab.absolute_position(), tab.size());
                let (middle, from, to) = if strip {
                    (at.x + extent.width / 2.0, start.x, start.x + size.width)
                } else {
                    (at.y + extent.height / 2.0, start.y, start.y + size.height)
                };
                if middle > from && middle < to {
                    return;
                }
                middle <= from
            }
            None => index(label) < index(TABS.into_iter().find(|tab| shown(ui, tab).is_some()).unwrap()),
        };
        let position = LogicalPosition::new(start.x + size.width / 2.0, start.y + size.height / 2.0);
        ui.dispatch(WindowEvent::PointerMoved { position });
        ui.dispatch(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: if back { 20.0 } else { -20.0 } });
        ui.update().unwrap();
    }
    panic!("the wheel brought no {label} tab into view");
}

/// A heading stands above its card, outside it.
fn heading_above(ui: &SettingsUi, heading: &str, card: &str) {
    let text = element(ui, heading, AccessibleRole::Text);
    let group = element(ui, card, AccessibleRole::Groupbox);
    let (bottom, top) = (text.absolute_position().y + text.size().height, group.absolute_position().y);
    let (left, inside) = (text.absolute_position().x, group.absolute_position().x);
    assert!(bottom <= top, "{heading:?} ends at {bottom}, below its card's top {top}");
    assert!(left >= inside, "{heading:?} starts at {left}, left of its card at {inside}");
}

fn scroll(ui: &mut SettingsUi, delta_y: f32) {
    ui.dispatch(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(220.0, 250.0),
        delta_x: 0.0,
        delta_y,
    });
    ui.update().unwrap();
}

fn section(ui: &mut SettingsUi, label: &str, index: i32) {
    reveal(ui, label);
    let tab = element(ui, label, AccessibleRole::Tab);
    let at = tab.absolute_position();
    let size = tab.size();
    click(
        ui,
        LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0),
    );
    ui.update().unwrap();
    assert_eq!(ui.component().get_selected_section(), index);
    assert!(
        !ui.text_editor_focused(),
        "switching sections releases text focus"
    );
}

#[test]
fn panel_renders_on_the_shared_device_and_applies_settings() {
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");

    // The scene and the panel use one device and queue.
    let scene_target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let mut scene = SceneRenderer::new(&gpu.device, &gpu.queue, scene_target.format());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    let (view, proj) = demo_camera(1.0, 0.0);
    let target = scene_target.create_view(&Default::default());
    scene.render_views(
        &mut encoder,
        &[ViewTarget {
            view,
            proj,
            target: &target,
            viewport: Viewport::full(64, 64),
        }],
        0.0,
    );
    gpu.queue.submit([encoder.finish()]);

    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(
        MemoryStore::default(),
    )));
    let acks = Rc::new(RefCell::new(Vec::new()));
    settings.borrow_mut().subscribe({
        let acks = acks.clone();
        move |ack| acks.borrow_mut().push(ack.change.clone())
    });
    let shared = SharedGpu {
        instance: gpu.instance.clone(),
        device: gpu.device.clone(),
        queue: gpu.queue.clone(),
    };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 560), 1.0).unwrap();

    // (b) The panel renders into a texture and carries Slint's attribution.
    assert!(ui.update().unwrap(), "the first update renders");
    assert!(!ui.update().unwrap(), "nothing changed, nothing rendered");
    let pixels = read_rgba8(&gpu.device, &gpu.queue, ui.texture());
    let opaque = pixels.chunks_exact(4).filter(|p| p[3] > 200).count();
    let distinct: std::collections::HashSet<_> = pixels.chunks_exact(4).collect();
    assert!(
        opaque > 640 * 560 / 2,
        "the panel background is drawn ({opaque} opaque pixels)"
    );
    assert!(
        distinct.len() > 20,
        "the panel has content ({} colours)",
        distinct.len()
    );
    section(&mut ui, "Achievements", 7);
    section(&mut ui, "Debug", 8);
    section(&mut ui, "About", 9);
    assert!(
        ElementHandle::find_by_accessible_label(ui.component(), "#MadeWithSlint")
            .next()
            .is_some(),
        "the AboutSlint attribution is in the panel"
    );
    assert!(
        ElementHandle::find_by_element_type_name(ui.component(), "AboutSlint")
            .next()
            .is_some(),
        "AboutSlint element present"
    );
    let version = ui.component().get_version();
    assert!(!version.is_empty() && version == xem_ui::VERSION.trim_start_matches('v'), "{version}");
    element(&ui, "Version", AccessibleRole::Text);
    element(&ui, &version, AccessibleRole::Text);
    // English (Perfect Works) names the Perfect Works Build release its text
    // is from, as the locale's README does.
    let readme = include_str!("../../xem-core/locale/en-x-pw/README.md");
    let release = readme.split("The text is from Perfect Works Build ").nth(1).and_then(|rest| rest.split_whitespace().next());
    element(&ui, &format!("Perfect Works Build {}", release.expect("the README names the release")), AccessibleRole::Text);

    // (c) Pointer input on the panel goes through the settings service.
    section(&mut ui, "Graphics", 1);
    let checkbox = element(&ui, "Show FPS", AccessibleRole::Switch);
    let at = checkbox.absolute_position();
    let size = checkbox.size();
    click(
        &ui,
        LogicalPosition::new(at.x + 8.0, at.y + size.height / 2.0),
    );
    assert!(settings.borrow().settings().presentation.show_fps);
    assert_eq!(
        acks.borrow().as_slice(),
        [xem_settings::SettingChange::ShowFps(true)]
    );
    assert!(
        ui.update().unwrap(),
        "the acknowledged change redraws the panel"
    );

    // Changes from elsewhere appear in the current section.
    settings
        .borrow_mut()
        .apply(xem_settings::SettingChange::ShowFps(false))
        .unwrap();
    assert_eq!(checkbox.accessible_checked(), Some(false));
    // A toggle's whole row toggles it, its label too.
    assert!(ElementHandle::find_by_accessible_label(ui.component(), "A frame counter in the corner.").next().is_none());
    let label = element(&ui, "Show FPS", AccessibleRole::Switch);
    let at = label.absolute_position();
    click(&ui, LogicalPosition::new(at.x + 4.0, at.y + label.size().height / 2.0));
    assert!(settings.borrow().settings().presentation.show_fps, "clicking the row toggles it");
    settings
        .borrow_mut()
        .apply(xem_settings::SettingChange::ShowFps(false))
        .unwrap();
    section(&mut ui, "Audio", 0);
    let slider = element(&ui, "Master volume", AccessibleRole::Slider);
    let at = slider.absolute_position();
    let size = slider.size();
    click(
        &ui,
        LogicalPosition::new(at.x + size.width * 0.25, at.y + size.height / 2.0),
    );
    let volume = settings.borrow().settings().master_volume;
    assert!(
        (15..=35).contains(&volume),
        "volume follows the click: {volume}"
    );
    assert_eq!(
        slider
            .accessible_value()
            .unwrap()
            .parse::<f32>()
            .unwrap()
            .round() as u8,
        volume
    );

    // Pointer edits select discrete rates, with the thumb staying exactly on
    // the selected notch even while the pointer is between notches.
    section(&mut ui, "Time", 4);
    ui.component()
        .set_time_status("29 of 30 seconds available · 184.2 MiB used".into());
    ui.update().unwrap();
    assert!(
        ElementHandle::find_by_accessible_label(
            ui.component(),
            "29 of 30 seconds available · 184.2 MiB used"
        )
        .next()
        .is_some()
    );
    assert!(
        ElementHandle::find_by_accessible_label(ui.component(), "Fast-forward")
            .all(|e| e.accessible_role() != Some(AccessibleRole::Checkbox)),
        "FF has no checkbox"
    );
    for note in ["Off: the game runs at its own speed.", "On: the game runs at the speed below; music keeps its tempo."] {
        assert!(ElementHandle::find_by_accessible_label(ui.component(), note).next().is_none(), "no note beside fast-forward's button");
    }
    assert_eq!(ui.component().get_rewind_interval_seconds(), 1);
    ui.component().invoke_rewind_interval_edited(3);
    assert_eq!(settings.borrow().settings().rewind_interval_seconds, 3);
    assert_eq!(ui.component().get_rewind_interval_seconds(), 3);
    assert_eq!(ui.component().get_rewind_history_seconds(), 30);
    ui.component().invoke_rewind_history_edited(10);
    assert_eq!(settings.borrow().settings().rewind_history_seconds, 10);
    assert_eq!(ui.component().get_rewind_history_seconds(), 10);
    for label in [
        "Rewind interval in seconds",
        "Rewind history length in seconds",
    ] {
        let field = ElementHandle::find_by_accessible_label(ui.component(), label)
            .next()
            .unwrap();
        assert!(field.size().width <= 105.0, "{label} is compact");
    }
    scroll(&mut ui, -200.0);
    let rate_slider = element(&ui, "Fast-forward rate", AccessibleRole::Slider);
    assert_eq!(rate_slider.accessible_value().as_deref(), Some("2"));
    let at = rate_slider.absolute_position();
    let size = rate_slider.size();
    let center = LogicalPosition::new(
        at.x + 10.0 + (size.width - 20.0) * 0.4,
        at.y + size.height / 2.0,
    );
    ui.dispatch(WindowEvent::PointerMoved { position: center });
    ui.dispatch(WindowEvent::PointerPressed {
        position: center,
        button: PointerEventButton::Left,
    });
    let between = LogicalPosition::new(center.x + (size.width - 20.0) * 0.06, center.y);
    ui.dispatch(WindowEvent::PointerMoved { position: between });
    assert_eq!(
        rate_slider.accessible_value().as_deref(),
        Some("2"),
        "thumb snaps back to the 10× notch during the drag"
    );
    assert_eq!(
        settings.borrow().settings().fast_forward_rate,
        xem_settings::FastForwardRate::Fixed(10)
    );
    let next = LogicalPosition::new(center.x + (size.width - 20.0) * 0.15, center.y);
    ui.dispatch(WindowEvent::PointerMoved { position: next });
    assert_eq!(rate_slider.accessible_value().as_deref(), Some("3"));
    assert_eq!(
        settings.borrow().settings().fast_forward_rate,
        xem_settings::FastForwardRate::Fixed(15)
    );
    ui.dispatch(WindowEvent::PointerReleased {
        position: next,
        button: PointerEventButton::Left,
    });
    ui.dispatch(WindowEvent::KeyPressed {
        text: xem_ui::Key::End.into(),
    });
    ui.dispatch(WindowEvent::KeyReleased {
        text: xem_ui::Key::End.into(),
    });
    assert_eq!(rate_slider.accessible_value().as_deref(), Some("5"));
    assert_eq!(
        settings.borrow().settings().fast_forward_rate,
        xem_settings::FastForwardRate::Uncapped
    );
    section(&mut ui, "Controls", 2);
    let inversion = element(&ui, "LT and RT rewind and fast-forward", AccessibleRole::Switch);
    let at = inversion.absolute_position();
    let size = inversion.size();
    click(
        &ui,
        LogicalPosition::new(at.x + 8.0, at.y + size.height / 2.0),
    );
    assert!(settings.borrow().settings().invert_trigger_chords);
    assert_eq!(inversion.accessible_checked(), Some(true));

    let requests = Rc::new(RefCell::new(Vec::new()));
    ui.on_app_request({
        let requests = requests.clone();
        move |request| requests.borrow_mut().push(request)
    });
    section(&mut ui, "Time", 4);
    scroll(&mut ui,-2000.0);
    let focus_pause = element(&ui,"Pause when the window loses focus",AccessibleRole::Switch);
    assert_eq!(focus_pause.accessible_checked(),Some(true));
    let at = focus_pause.absolute_position();
    let size = focus_pause.size();
    click(&ui,LogicalPosition::new(at.x+8.0,at.y+size.height/2.0));
    assert!(!settings.borrow().settings().pause_on_focus_loss);
    assert_eq!(focus_pause.accessible_checked(),Some(false));
    section(&mut ui, "Controls", 2);
    section(&mut ui, "Time", 4);
    requests.borrow_mut().clear();
    let hold = element(&ui, "Hold to rewind", AccessibleRole::Button);
    let at = hold.absolute_position();
    let size = hold.size();
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    ui.dispatch(WindowEvent::PointerMoved { position });
    ui.dispatch(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    assert_eq!(
        requests.borrow().as_slice(),
        [xem_settings::AppRequest::UiRewind(true)]
    );
    ui.update().unwrap();
    ui.cancel_pointer();
    assert_eq!(
        requests.borrow().as_slice(),
        [
            xem_settings::AppRequest::UiRewind(true),
            xem_settings::AppRequest::UiRewind(false)
        ]
    );
    ui.update().unwrap();
    assert_eq!(
        requests.borrow().len(),
        2,
        "a later widget update cannot repeat the release"
    );
    section(&mut ui, "Shortcuts", 3);
    press(&ui, &element(&ui, "Bind Save state", AccessibleRole::Button));
    ui.update().unwrap();
    assert!(
        ui.listening() && !ui.text_editor_focused(),
        "the host can tell a binding listening from app shortcuts (and shows no on-screen keyboard)"
    );
    assert!(ui.cancel_dialog(), "the host's Escape stops it listening");
    assert!(!ui.listening());

    // A narrow window shows the sections as a strip of tabs above the same form.
    section(&mut ui, "Time", 4);
    ui.resize((360, 440), 1.0);
    ui.update().unwrap();
    section(&mut ui, "Audio", 0);
    let strip = element(&ui, "Audio", AccessibleRole::Tab);
    assert!(strip.size().height <= 56.0, "the strip keeps its height: {:?}", strip.size());
    ui.component().set_selected_section(4);
    ui.update().unwrap();
    for label in [
        "Rewind interval in seconds",
        "Rewind history length in seconds",
    ] {
        let field = ElementHandle::find_by_accessible_label(ui.component(), label)
            .next()
            .unwrap();
        let at = field.absolute_position();
        let size = field.size();
        assert!(
            size.width <= 105.0 && at.x + size.width < 332.0,
            "{label} leaves room for the scrollbar"
        );
    }
    ui.resize((360, 300), 1.0);
    ui.update().unwrap();
    let rate_below = |ui: &SettingsUi| {
        ElementHandle::find_by_accessible_label(ui.component(), "Fast-forward rate")
            .filter(|e| e.accessible_role() == Some(AccessibleRole::Slider))
            .all(|e| e.absolute_position().y >= 300.0)
    };
    assert!(rate_below(&ui), "the speed slider starts below the compact viewport");
    let row = element(&ui, "Rewind history", AccessibleRole::Switch);
    let at = row.absolute_position();
    let size = row.size();
    let from = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    // Up past the panel's top, as a finger slides off it.
    let to = LogicalPosition::new(from.x, -60.0);
    ui.dispatch(WindowEvent::PointerMoved { position: from });
    ui.dispatch(WindowEvent::PointerPressed {
        position: from,
        button: PointerEventButton::Left,
    });
    ui.dispatch(WindowEvent::PointerMoved {
        position: LogicalPosition::new(from.x, from.y - 15.0),
    });
    ui.dispatch(WindowEvent::PointerMoved { position: to });
    ui.dispatch(WindowEvent::PointerReleased {
        position: to,
        button: PointerEventButton::Left,
    });
    ui.update().unwrap();
    assert!(!rate_below(&ui), "dragging the compact form reveals the speed slider");

    // Touch events on the Android host arrive as logical pointer events.
    ui.resize((1064, 1470), 2.625);
    ui.component().set_selected_section(0);
    ui.update().unwrap();
    section(&mut ui, "Saves", 5);
}

#[test]
fn binaural_is_a_fourth_sound_mode_with_its_options() {
    use xem_settings::{AudioOutput, SettingChange};
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let acks = Rc::new(RefCell::new(Vec::new()));
    settings.borrow_mut().subscribe({
        let acks = acks.clone();
        move |ack| acks.borrow_mut().push(ack.change.clone())
    });
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 560), 1.0).unwrap();
    ui.update().unwrap();
    assert!(ElementHandle::find_by_accessible_label(ui.component(), "Music immersion").next().is_none(), "only under Binaural");
    ui.component().invoke_audio_output_edited(2);
    ui.component().invoke_audio_output_edited(3);
    ui.update().unwrap();
    {
        let current = settings.borrow();
        assert!(current.settings().binaural.enabled);
        assert_eq!(current.settings().audio_output, AudioOutput::Wide, "Wide is what disabling gives back");
        assert_eq!(current.settings().game_sound_mode(), 1, "the game plays in Stereo");
    }
    assert_eq!(ui.component().get_audio_output(), 3);
    element(&ui, "Music immersion", AccessibleRole::Slider);
    ui.component().invoke_binaural_edited("immersion".into(), 40);
    ui.component().invoke_binaural_edited("effects".into(), 0);
    ui.component().invoke_binaural_edited("head".into(), 1);
    element(&ui, "VR: Stationary music", AccessibleRole::Switch);
    assert!(ElementHandle::find_by_accessible_label(ui.component(), "Compare with Stereo").next().is_none());
    let binaural = settings.borrow().settings().binaural;
    assert_eq!((binaural.music_immersion, binaural.positional_effects, binaural.head_tracked_music, binaural.spatial_music), (40, false, true, true));
    ui.component().invoke_audio_output_edited(1);
    ui.update().unwrap();
    assert!(!settings.borrow().settings().binaural.enabled, "an original mode ends Binaural");
    assert_eq!(settings.borrow().settings().binaural.music_immersion, 40, "its options are kept");
    assert!(acks.borrow().iter().all(|change| matches!(change, SettingChange::Binaural(_) | SettingChange::AudioOutput(_))));
}

#[test]
fn graphics_choices_go_through_the_settings_service() {
    use xem_settings::{GraphicsProfile, SettingChange};
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let acks = Rc::new(RefCell::new(Vec::new()));
    settings.borrow_mut().subscribe({
        let acks = acks.clone();
        move |ack| acks.borrow_mut().push(ack.change.clone())
    });
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 1400), 1.0).unwrap();
    ui.update().unwrap();
    section(&mut ui, "Graphics", 1);
    assert!(
        ElementHandle::find_by_accessible_label(ui.component(), "Bloom").next().is_none(),
        "Modern (the default) shows no effect sliders"
    );
    let panel = ui.component();
    panel.invoke_graphics_edited("profile".into(), 1);
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().graphics.profile, GraphicsProfile::Hd2d);
    // The effect rows are created as the section scrolls to them.
    ui.update().unwrap();
    for _ in 0..8 {
        if ElementHandle::find_by_accessible_label(ui.component(), "Bloom").any(|e| e.accessible_role() == Some(AccessibleRole::Slider)) {
            break;
        }
        scroll(&mut ui, -200.0);
    }
    element(&ui, "Bloom", AccessibleRole::Slider);
    ui.component().invoke_effect_edited(5, 20);
    assert_eq!(settings.borrow().settings().graphics.hd2d.bloom, 20);
    // The effects stand under the HD-2D heading, below the card holding
    // Profile and above Motion and framing.
    heading_above(&ui, "HD-2D", "HD-2D effects");
    let top = |label: &str| element(&ui, label, AccessibleRole::Groupbox).absolute_position().y;
    let bottom = |label: &str| {
        let card = element(&ui, label, AccessibleRole::Groupbox);
        card.absolute_position().y + card.size().height
    };
    assert!(bottom("Look") <= element(&ui, "HD-2D", AccessibleRole::Text).absolute_position().y, "the effects follow the Look card");
    assert!(bottom("HD-2D effects") <= top("Motion and framing"));
    // Reset Defaults, on the heading's line at its right, gives every
    // slider its default, one moved by hand too (Lighting, 60 by default).
    let reset = element(&ui, "Reset Defaults", AccessibleRole::Button);
    let heading = element(&ui, "HD-2D", AccessibleRole::Text);
    let card = element(&ui, "HD-2D effects", AccessibleRole::Groupbox);
    assert!(reset.absolute_position().y + reset.size().height <= card.absolute_position().y, "above the card");
    assert!(reset.absolute_position().y <= heading.absolute_position().y + heading.size().height, "on the heading's line");
    let right = card.absolute_position().x + card.size().width - (reset.absolute_position().x + reset.size().width);
    assert!((0.0..1.0).contains(&right), "at the card's right edge ({right} px in)");
    press(&ui, &element(&ui, "Lighting", AccessibleRole::Slider));
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().graphics.hd2d.lighting, 50, "the slider's middle");
    press(&ui, &reset);
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().graphics.hd2d, xem_settings::EffectLevels::HD2D);
    for (label, level) in [("Lighting", "60"), ("Bloom", "50")] {
        assert_eq!(element(&ui, label, AccessibleRole::Slider).accessible_value().as_deref(), Some(level), "{label} after Reset Defaults");
    }
    ui.component().invoke_effect_edited(5, 20);
    ui.component().invoke_graphics_edited("profile".into(), 3);
    ui.update().unwrap();
    // Custom's sliders show its own levels (none by default), under its name.
    heading_above(&ui, "Custom", "Effects");
    assert_eq!(element(&ui, "Lighting", AccessibleRole::Slider).accessible_value().as_deref(), Some("0"), "Custom's level, not HD-2D's");
    press(&ui, &element(&ui, "Dithering", AccessibleRole::Switch));
    ui.component().invoke_effect_edited(8, -40);
    ui.update().unwrap();
    let graphics = settings.borrow().settings().graphics;
    assert!(graphics.custom_fidelity.dithering, "Custom's own limits change");
    assert_eq!(graphics.custom_effects.focus, -40, "Custom's own levels change");
    assert_eq!(graphics.hd2d.bloom, 20, "HD-2D's levels are kept");
    // Custom's Reset Defaults: its levels and limits (a switch toggled by
    // hand too), HD-2D's kept.
    press(&ui, &element(&ui, "Reset Defaults", AccessibleRole::Button));
    ui.update().unwrap();
    let graphics = settings.borrow().settings().graphics;
    assert_eq!((graphics.custom_effects, graphics.custom_fidelity, graphics.hd2d.bloom), (xem_settings::EffectLevels::OFF, xem_settings::Fidelity::MODERN, 20));
    assert_eq!(element(&ui, "Dithering", AccessibleRole::Switch).accessible_checked(), Some(false), "the switch shows the reset");
    ui.component().invoke_graphics_edited("scale".into(), 99);
    assert_eq!(settings.borrow().settings().graphics.internal_scale, 3 - 3, "an invalid scale is refused");
    ui.component().invoke_graphics_edited("widescreen".into(), 1);
    assert!(settings.borrow().settings().graphics.widescreen);
    assert!(acks.borrow().iter().all(|change| matches!(change, SettingChange::Graphics(_))));
}

#[test]
fn a_headset_shows_the_screen_or_the_diorama_and_recenters_through_the_shared_services() {
    use xem_settings::{AppAction, AppRequest, DioramaTurns, GraphicsProfile, HeadsetView, SettingChange, XrScreen};
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let acks = Rc::new(RefCell::new(Vec::new()));
    settings.borrow_mut().subscribe({
        let acks = acks.clone();
        move |ack| acks.borrow_mut().push(ack.change.clone())
    });
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    // Tall enough that every row of the section is made.
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 4000), 1.0).unwrap();
    let requests = Rc::new(RefCell::new(Vec::new()));
    ui.on_app_request({ let requests = requests.clone(); move |request| requests.borrow_mut().push(request) });
    ui.update().unwrap();
    section(&mut ui, "Graphics", 1);
    let shown = |ui: &SettingsUi, label: &str| ElementHandle::find_by_accessible_label(ui.component(), label).next().is_some();
    assert!(shown(&ui, "Headset view") && shown(&ui, "Headset screen distance in centimetres"), "the screen by default");
    assert!(!shown(&ui, "Diorama scale") && !shown(&ui, "Reset diorama") && !shown(&ui, "Recenter"), "no diorama rows, no Recenter out of a headset");
    ui.component().invoke_graphics_edited("xr-view".into(), 1);
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().graphics.xr.view, HeadsetView::Diorama);
    for label in ["Diorama scale", "Diorama table height from the head in centimetres", "Diorama table distance in centimetres", "Diorama table tilt", "Diorama table turns", "Reset diorama"] {
        assert!(shown(&ui, label), "the diorama's {label}");
    }
    assert!(shown(&ui, "Headset screen distance in centimetres"), "the screen it gives way to keeps its rows");
    assert!(!shown(&ui, "Passthrough") && !shown(&ui, "Recenter"), "passthrough only where offered, Recenter in a headset");
    // Every row through the settings service, within its bounds.
    for (key, value) in [("xr-scale", 250), ("xr-height", -60), ("xr-table-distance", 90), ("xr-tilt", 15), ("xr-turns", 2)] {
        ui.component().invoke_graphics_edited(key.into(), value);
    }
    let xr = settings.borrow().settings().graphics.xr;
    assert_eq!((xr.diorama_scale, xr.diorama_height_cm, xr.diorama_distance_cm, xr.diorama_tilt_deg, xr.diorama_turns), (250, -60, 90, 15, DioramaTurns::Fixed));
    ui.component().invoke_graphics_edited("xr-scale".into(), 401);
    assert_eq!(settings.borrow().settings().graphics.xr.diorama_scale, 250, "beyond 400% is refused");
    assert_eq!(ui.component().get_gfx_xr_scale(), 250, "and the panel shows the kept scale");
    // The note: HD-2D's effects are not drawn in the diorama.
    assert_eq!(ui.component().get_gfx_xr_note(), "", "Modern has none to leave out");
    ui.component().invoke_graphics_edited("profile".into(), 1);
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().graphics.profile, GraphicsProfile::Hd2d);
    assert!(ui.component().get_gfx_xr_note().contains("does not draw"), "{}", ui.component().get_gfx_xr_note());
    // Reset diorama: its size, place and turns, the view kept.
    press(&ui, &element(&ui, "Reset diorama", AccessibleRole::Button));
    assert_eq!(settings.borrow().settings().graphics.xr, XrScreen { view: HeadsetView::Diorama, ..XrScreen::default() });
    // In a headset: Recenter is an app request, and passthrough a row where offered.
    ui.set_in_headset(true);
    ui.set_passthrough_offered(true);
    ui.update().unwrap();
    press(&ui, &element(&ui, "Recenter", AccessibleRole::Button));
    assert_eq!(requests.borrow().as_slice(), [AppRequest::Action(AppAction::Recenter)]);
    press(&ui, &element(&ui, "Passthrough", AccessibleRole::Switch));
    assert!(settings.borrow().settings().graphics.xr.passthrough);
    // The screen again: Recenter stays (it places the screen too).
    ui.component().invoke_graphics_edited("xr-view".into(), 0);
    ui.update().unwrap();
    assert!(!shown(&ui, "Diorama scale") && shown(&ui, "Recenter"));
    assert!(acks.borrow().iter().all(|change| matches!(change, SettingChange::Graphics(_))));
}

#[test]
fn quit_asks_first_and_fullscreen_is_a_setting_where_hosts_offer_them() {
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 560), 1.0).unwrap();
    ui.update().unwrap();
    section(&mut ui, "Graphics", 1);
    let shown = |ui: &SettingsUi, label: &str| ElementHandle::find_by_accessible_label(ui.component(), label).next().is_some();
    assert!(!shown(&ui, "Quit") && !shown(&ui, "Fullscreen"), "a host that offers neither (the browser) shows neither");

    let quits = Rc::new(Cell::new(0));
    ui.on_quit({
        let quits = quits.clone();
        move || quits.set(quits.get() + 1)
    });
    ui.set_fullscreen_offered(true);
    ui.update().unwrap();
    press(&ui, &element(&ui, "Fullscreen", AccessibleRole::Switch));
    assert!(settings.borrow().settings().presentation.fullscreen, "Fullscreen goes through the settings service");

    let header_quit = element(&ui, "Quit", AccessibleRole::Button);
    let open = |ui: &mut SettingsUi| {
        press(ui, &header_quit);
        ui.update().unwrap();
        assert!(ui.component().get_quit_confirming(), "Quit asks first");
    };
    // The confirmation's own Quit, below the header's.
    let confirm = |ui: &SettingsUi| {
        ElementHandle::find_by_accessible_label(ui.component(), "Quit")
            .find(|e| e.accessible_role() == Some(AccessibleRole::Button) && e.absolute_position().y > 100.0)
            .expect("the confirmation's Quit")
    };
    open(&mut ui);
    press(&ui, &element(&ui, "Cancel", AccessibleRole::Button));
    assert!(!ui.component().get_quit_confirming(), "Cancel closes it");
    open(&mut ui);
    click(&ui, LogicalPosition::new(24.0, 540.0));
    assert!(!ui.component().get_quit_confirming(), "so does a press beside it");
    open(&mut ui);
    assert!(ui.cancel_dialog(), "the host's Escape closes the open confirmation");
    assert!(!ui.cancel_dialog(), "and then has none to close (the host closes the panel)");
    // Keys stay in it: Tab moves between Cancel and Quit only, and Return
    // presses the one it is on.
    open(&mut ui);
    key(&ui, xem_ui::Key::Tab);
    key(&ui, xem_ui::Key::Return);
    assert!(!ui.component().get_quit_confirming(), "Tab first reaches Cancel");
    open(&mut ui);
    for _ in 0..3 {
        key(&ui, xem_ui::Key::Tab);
    }
    key(&ui, xem_ui::Key::Return);
    assert!(!ui.component().get_quit_confirming(), "the third Tab is back on Cancel");
    assert_eq!(quits.get(), 0, "nothing so far quits");
    open(&mut ui);
    key(&ui, xem_ui::Key::Tab);
    key(&ui, xem_ui::Key::Tab);
    key(&ui, xem_ui::Key::Return);
    assert_eq!(quits.get(), 1, "Return on its Quit quits");
    open(&mut ui);
    press(&ui, &confirm(&ui));
    assert_eq!(quits.get(), 2, "and so does a press on it");
    assert!(!ui.component().get_quit_confirming());
}

#[test]
fn random_battles_are_chosen_in_the_gameplay_section_through_the_settings_service() {
    use xem_settings::{RandomBattles, SettingChange};
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let acks = Rc::new(RefCell::new(Vec::new()));
    settings.borrow_mut().subscribe({
        let acks = acks.clone();
        move |ack| acks.borrow_mut().push(ack.change.clone())
    });
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 560), 1.0).unwrap();
    ui.update().unwrap();
    section(&mut ui, "Gameplay", 6);
    // A button group, as Encounter rate's below it; its Original is the
    // section's first.
    element(&ui, "Random battles", AccessibleRole::RadioGroup);
    let option = |ui: &SettingsUi, label: &str| {
        ElementHandle::find_by_accessible_label(ui.component(), label)
            .filter(|e| e.accessible_role() == Some(AccessibleRole::RadioButton))
            .min_by(|a, b| a.absolute_position().y.total_cmp(&b.absolute_position().y))
            .unwrap_or_else(|| panic!("no option {label:?}"))
    };
    assert_eq!(ui.component().get_random_battles(), 0, "the default policy");
    assert_eq!(option(&ui, "Not while platforming").accessible_checked(), Some(true));
    // A choice is the service's: applied, acknowledged and saved.
    press(&ui, &option(&ui, "Original"));
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().random_battles, RandomBattles::Original);
    assert_eq!(acks.borrow().last(), Some(&SettingChange::RandomBattles(RandomBattles::Original)));
    assert_eq!(option(&ui, "Original").accessible_checked(), Some(true));
    // An agent's change shows in the panel.
    settings.borrow_mut().apply(SettingChange::RandomBattles(RandomBattles::NotWhilePlatforming)).unwrap();
    ui.update().unwrap();
    assert_eq!(ui.component().get_random_battles(), 0);
    assert_eq!(option(&ui, "Not while platforming").accessible_checked(), Some(true));
    let mut reloaded = SettingsService::with_defaults(MemoryStore::default());
    reloaded.import(&settings.borrow().export()).unwrap();
    assert_eq!(reloaded.settings().random_battles, RandomBattles::NotWhilePlatforming);
    // The rate of the ones left on, beside it.
    use xem_settings::EncounterRate;
    element(&ui, "Encounter rate", AccessibleRole::RadioGroup);
    assert_eq!(ui.component().get_encounter_rate(), 0, "the original's rate");
    ui.component().invoke_gameplay_edited("encounter-rate".into(), 1);
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().encounter_rate, EncounterRate::Half);
    assert_eq!(acks.borrow().last(), Some(&SettingChange::EncounterRate(EncounterRate::Half)));
    assert_eq!(ui.component().get_encounter_rate(), 1);
}

#[test]
fn text_speed_auto_advance_and_movie_skipping_are_chosen_in_the_gameplay_section_through_the_settings_service() {
    use xem_settings::{AutoAdvance, SettingChange, TextSpeed};
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let acks = Rc::new(RefCell::new(Vec::new()));
    settings.borrow_mut().subscribe({
        let acks = acks.clone();
        move |ack| acks.borrow_mut().push(ack.change.clone())
    });
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 900), 1.0).unwrap();
    ui.update().unwrap();
    section(&mut ui, "Gameplay", 6);
    let shown = |ui: &SettingsUi, label: &str| ElementHandle::find_by_accessible_label(ui.component(), label).next().is_some();
    assert_eq!(ui.component().get_text_speed(), 0, "the original's speed");
    assert!(!shown(&ui, "Auto-advance wait on each page"), "the wait shows only with auto-advance on");
    // Every choice is the service's: applied, acknowledged and saved.
    ui.component().invoke_gameplay_edited("text-speed".into(), 2);
    let auto = element(&ui, "Auto-advance dialogue", AccessibleRole::Switch);
    press(&ui, &auto);
    ui.update().unwrap();
    assert!(shown(&ui, "Auto-advance wait on each page"));
    for note in [
        "Choices always wait for you.",
        "Half: the field's random battles left on come half as often for the same walk. The world map's keep their rate.",
        "Wherever the original game has them.",
    ] {
        assert!(!shown(&ui, note), "no helper text: {note}");
    }
    // But for the encounter rate's, below it: Half doubles the rewards.
    let note = element(&ui, "Half also doubles the EXP, G and deathblow progress that battles give.", AccessibleRole::Text);
    let rate = element(&ui, "Encounter rate", AccessibleRole::RadioGroup);
    assert!(note.absolute_position().y >= rate.absolute_position().y + rate.size().height, "below the setting");
    ui.component().invoke_gameplay_edited("auto-advance-dwell".into(), 90);
    press(&ui, &element(&ui, "Movies can be skipped", AccessibleRole::Switch));
    ui.update().unwrap();
    {
        let current = settings.borrow();
        let current = current.settings();
        assert_eq!((current.text_speed, current.auto_advance, current.movie_skip), (TextSpeed::Instant, AutoAdvance { enabled: true, dwell: 90 }, true));
    }
    assert_eq!(*acks.borrow(), [SettingChange::TextSpeed(TextSpeed::Instant), SettingChange::AutoAdvance(AutoAdvance { enabled: true, dwell: 120 }),
        SettingChange::AutoAdvance(AutoAdvance { enabled: true, dwell: 90 }), SettingChange::MovieSkip(true)]);
    // A refused wait leaves the shown one; an agent's change shows.
    ui.component().invoke_gameplay_edited("auto-advance-dwell".into(), 5);
    ui.update().unwrap();
    assert_eq!(ui.component().get_auto_advance_dwell(), 90);
    settings.borrow_mut().apply(SettingChange::AutoAdvance(AutoAdvance { enabled: false, dwell: 90 })).unwrap();
    settings.borrow_mut().apply(SettingChange::TextSpeed(TextSpeed::Fast)).unwrap();
    ui.update().unwrap();
    assert!(!ui.component().get_auto_advance() && !shown(&ui, "Auto-advance wait on each page"));
    assert_eq!(ui.component().get_text_speed(), 1);
}

#[test]
fn skipping_disc_load_times_is_chosen_in_the_gameplay_section_through_the_settings_service() {
    use xem_settings::SettingChange;
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let acks = Rc::new(RefCell::new(Vec::new()));
    settings.borrow_mut().subscribe({
        let acks = acks.clone();
        move |ack| acks.borrow_mut().push(ack.change.clone())
    });
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 900), 1.0).unwrap();
    ui.update().unwrap();
    section(&mut ui, "Gameplay", 6);
    // Off by default, in a card of its own under the dialogue's and movies'.
    assert!(!ui.component().get_fast_disc(), "the disc's pace by default");
    let toggle = element(&ui, "Skip disc load times", AccessibleRole::Switch);
    let movies = element(&ui, "Movies can be skipped", AccessibleRole::Switch);
    assert!(toggle.absolute_position().y > movies.absolute_position().y + movies.size().height, "below the movies' setting");
    element(&ui, "Loading", AccessibleRole::Groupbox);
    // The choice is the service's: applied, acknowledged and saved.
    press(&ui, &toggle);
    ui.update().unwrap();
    assert!(settings.borrow().settings().fast_disc && ui.component().get_fast_disc());
    press(&ui, &toggle);
    ui.update().unwrap();
    assert!(!settings.borrow().settings().fast_disc && !ui.component().get_fast_disc());
    assert_eq!(*acks.borrow(), [SettingChange::FastDisc(true), SettingChange::FastDisc(false)]);
    // An agent's change shows.
    settings.borrow_mut().apply(SettingChange::FastDisc(true)).unwrap();
    ui.update().unwrap();
    assert!(ui.component().get_fast_disc());
}

#[test]
fn the_game_texts_language_is_chosen_in_the_gameplay_section_through_the_settings_service() {
    use xem_settings::{Language, SettingChange};
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let acks = Rc::new(RefCell::new(Vec::new()));
    settings.borrow_mut().subscribe({
        let acks = acks.clone();
        move |ack| acks.borrow_mut().push(ack.change.clone())
    });
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 900), 1.0).unwrap();
    ui.update().unwrap();
    section(&mut ui, "Gameplay", 6);
    let choice = element(&ui, "Game text language", AccessibleRole::Combobox);
    assert_eq!((ui.component().get_language(), choice.accessible_value().as_deref()), (0, Some("English")), "the original's by default");
    // Each language listed by its own name; a choice is the service's.
    press(&ui, &choice);
    ui.update().unwrap();
    element(&ui, "Português (Brasil)", AccessibleRole::ListItem).invoke_accessible_default_action();
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().language, Language::BrazilianPortuguese);
    assert_eq!(*acks.borrow(), [SettingChange::Language(Language::BrazilianPortuguese)]);
    assert_eq!(choice.accessible_value().as_deref(), Some("Português (Brasil)"));
    press(&ui, &choice);
    ui.update().unwrap();
    element(&ui, "Français", AccessibleRole::ListItem).invoke_accessible_default_action();
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().language, Language::French);
    assert_eq!(acks.borrow().last(), Some(&SettingChange::Language(Language::French)));
    assert_eq!((ui.component().get_language(), choice.accessible_value().as_deref()), (3, Some("Français")));
    press(&ui, &choice);
    ui.update().unwrap();
    element(&ui, "Italiano", AccessibleRole::ListItem).invoke_accessible_default_action();
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().language, Language::Italian);
    assert_eq!(acks.borrow().last(), Some(&SettingChange::Language(Language::Italian)));
    assert_eq!((ui.component().get_language(), choice.accessible_value().as_deref()), (4, Some("Italiano")));
    press(&ui, &choice);
    ui.update().unwrap();
    element(&ui, "Español", AccessibleRole::ListItem).invoke_accessible_default_action();
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().language, Language::Spanish);
    assert_eq!(acks.borrow().last(), Some(&SettingChange::Language(Language::Spanish)));
    assert_eq!((ui.component().get_language(), choice.accessible_value().as_deref()), (5, Some("Español")));
    press(&ui, &choice);
    ui.update().unwrap();
    element(&ui, "Deutsch", AccessibleRole::ListItem).invoke_accessible_default_action();
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().language, Language::German);
    assert_eq!(acks.borrow().last(), Some(&SettingChange::Language(Language::German)));
    assert_eq!((ui.component().get_language(), choice.accessible_value().as_deref()), (6, Some("Deutsch")));
    press(&ui, &choice);
    ui.update().unwrap();
    element(&ui, "简体中文", AccessibleRole::ListItem).invoke_accessible_default_action();
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().language, Language::SimplifiedChinese);
    assert_eq!(acks.borrow().last(), Some(&SettingChange::Language(Language::SimplifiedChinese)));
    assert_eq!((ui.component().get_language(), choice.accessible_value().as_deref()), (7, Some("简体中文")));
    // Perfect Works' English stands beside the original's.
    press(&ui, &choice);
    ui.update().unwrap();
    element(&ui, "English (Perfect Works)", AccessibleRole::ListItem).invoke_accessible_default_action();
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().language, Language::PerfectWorks);
    assert_eq!(acks.borrow().last(), Some(&SettingChange::Language(Language::PerfectWorks)));
    assert_eq!((ui.component().get_language(), choice.accessible_value().as_deref()), (1, Some("English (Perfect Works)")));
    // An agent's change shows.
    settings.borrow_mut().apply(SettingChange::Language(Language::English)).unwrap();
    ui.update().unwrap();
    assert_eq!((ui.component().get_language(), choice.accessible_value().as_deref()), (0, Some("English")));
}

/// Japanese text and the movies' and voices' language show only beside the
/// Japanese release's discs; a Japanese choice saved without them shows
/// English, as the game does.
#[test]
fn japanese_and_the_movies_and_voices_show_only_beside_the_japanese_discs() {
    use xem_settings::{Language, SettingChange, Voices};
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    settings.borrow_mut().apply(SettingChange::Language(Language::Japanese)).unwrap();
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 900), 1.0).unwrap();
    ui.update().unwrap();
    section(&mut ui, "Gameplay", 6);
    let languages = |ui: &SettingsUi| {
        use slint::Model;
        ui.component().get_languages().iter().map(|l| l.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(languages(&ui), ["English", "English (Perfect Works)", "Português (Brasil)", "Français", "Italiano", "Español", "Deutsch", "简体中文"]);
    assert_eq!(ui.component().get_language(), 0, "English without the Japanese discs");
    assert!(ElementHandle::find_by_accessible_label(ui.component(), "Movies and voices").next().is_none());
    ui.set_japanese_offered(true, settings.borrow().settings());
    ui.update().unwrap();
    assert_eq!(languages(&ui).last().map(String::as_str), Some("日本語"));
    assert_eq!(ui.component().get_language(), 8, "the Japanese choice");
    assert!(ElementHandle::find_by_accessible_label(ui.component(), "Movies and voices").next().is_some());
    assert_eq!(ui.component().get_voices(), 0, "English by default");
    ui.component().invoke_gameplay_edited("voices".into(), 1);
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().voices, Voices::Japanese);
    assert_eq!(ui.component().get_voices(), 1);
}

#[test]
fn every_section_tab_scrolls_into_a_narrow_panel_and_answers_a_click() {
    const SECTIONS: [&str; 10] = ["Audio", "Graphics", "Controls", "Shortcuts", "Time", "Saves", "Gameplay", "Achievements", "Debug", "About"];
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (344, 560), 1.0).unwrap();
    assert_eq!(ui.component().get_section_count(), SECTIONS.len() as i32);
    // Hosts make the panel min(640 × scale, width - 16) physical pixels
    // wide: a phone browser 360 CSS pixels wide, a 1080-pixel phone at
    // densities 3.0 (360 dp) and 2.75, the Android smoke's emulator (2.625),
    // a browser 320 wide, and the panel's least width.
    let tab = |ui: &SettingsUi, label: &str| {
        ElementHandle::find_by_accessible_label(ui.component(), label).find(|e| e.accessible_role() == Some(AccessibleRole::Tab))
    };
    for (size, scale) in [
        ((344, 560), 1.0), ((1064, 1470), 3.0), ((1064, 1470), 2.75),
        ((1064, 1470), 2.625), ((304, 560), 1.0), ((280, 560), 1.0),
    ] {
        ui.resize(size, scale);
        ui.component().set_selected_section(0);
        ui.update().unwrap();
        let width = size.0 as f32 / scale;
        // The tabs, a thumb wide at least and their labels whole (the
        // Achievements tab's word "Cheevos"), run on past the panel's edge.
        assert!(element(&ui, "Audio", AccessibleRole::Tab).size().width >= 64.0);
        assert!(tab(&ui, "About").is_none(), "About lies past the edge of a panel {width} wide");
        // A finger reaches each tab beside the one before it (where an edge
        // cuts it, on the part shown): the strip brings the tab chosen to
        // its middle, as far as edges cutting tabs through their middles
        // allow.
        for (index, label) in SECTIONS.into_iter().enumerate().skip(1) {
            let next = tab(&ui, label).unwrap_or_else(|| panic!("the {label} tab shows beside the one before it, {width} wide"));
            let list = element(&ui, "Settings sections", AccessibleRole::TabList);
            let from = next.absolute_position().x.max(list.absolute_position().x);
            let to = (next.absolute_position().x + next.size().width).min(list.absolute_position().x + list.size().width);
            assert!(to - from >= 30.0 && to <= width, "the {label} tab shows {from}..{to} in a panel {width} wide");
            click(&ui, LogicalPosition::new((from + to) / 2.0, next.absolute_position().y + next.size().height / 2.0));
            ui.update().unwrap();
            assert_eq!(ui.component().get_selected_section(), index as i32, "{label}, {width} wide");
            let (chosen, list) = (tab(&ui, label).unwrap(), element(&ui, "Settings sections", AccessibleRole::TabList));
            let (from, to) = (chosen.absolute_position().x, chosen.absolute_position().x + chosen.size().width);
            let (start, end) = (list.absolute_position().x, list.absolute_position().x + list.size().width);
            assert!(from >= start && to <= end, "the {label} tab chosen shows whole: {from}..{to} in {start}..{end}");
            let at_start = tab(&ui, "Audio").is_some_and(|audio| (audio.absolute_position().x - start - 2.0).abs() < 0.5);
            let at_end = tab(&ui, "About").is_some_and(|about| (about.absolute_position().x + about.size().width - end + 2.0).abs() < 0.5);
            let half_tab = (chosen.size().width + 4.0) / 2.0;
            assert!(at_start || at_end || ((from + to) / 2.0 - (start + end) / 2.0).abs() <= half_tab + 0.5, "the {label} tab is in the middle: {from}..{to} in {start}..{end}");
            if label == "Achievements" {
                assert!(ElementHandle::find_by_accessible_label(ui.component(), "Cheevos").next().is_some(), "the strip calls it Cheevos");
            }
        }
        // A mouse's wheel turns it back to its start.
        let list = element(&ui, "Settings sections", AccessibleRole::TabList);
        let over = LogicalPosition::new(list.absolute_position().x + list.size().width / 2.0, list.absolute_position().y + list.size().height / 2.0);
        ui.dispatch(WindowEvent::PointerMoved { position: over });
        for _ in 0..60 {
            ui.dispatch(WindowEvent::PointerScrolled { position: over, delta_x: 0.0, delta_y: 20.0 });
        }
        ui.update().unwrap();
        let audio = tab(&ui, "Audio").expect("the wheel brings Audio back");
        assert!((audio.absolute_position().x - list.absolute_position().x - 2.0).abs() < 0.5, "at the strip's start: {:?}", audio.absolute_position());
        assert!(tab(&ui, "About").is_none());
    }
    // The Android smoke's taps on its 1080x2400 screen, where the panel
    // (1064x1470 at 2.625) is at 8,465: Graphics at 370,722 and its Show FPS
    // switch at 930,1462 (below Scale, Force 4:3 and Filter), then Time,
    // half shown at the strip's edge, at 997,722 and Saves beside it at
    // 767,722.
    ui.resize((1064, 1470), 2.625);
    ui.component().set_selected_section(0);
    ui.update().unwrap();
    let tap = |ui: &mut SettingsUi, x: f32, y: f32| {
        click(ui, LogicalPosition::new((x - 8.0) / 2.625, (y - 465.0) / 2.625));
        ui.update().unwrap();
    };
    tap(&mut ui, 370.0, 722.0);
    assert_eq!(ui.component().get_selected_section(), 1, "the smoke's tap selects Graphics");
    tap(&mut ui, 930.0, 1462.0);
    assert!(settings.borrow().settings().presentation.show_fps, "the smoke's tap turns Show FPS on");
    for (x, label, index) in [(997.0, "Time", 4), (767.0, "Saves", 5)] {
        tap(&mut ui, x, 722.0);
        assert_eq!(ui.component().get_selected_section(), index, "the smoke's tap selects {label}");
    }

    // Saves' Backups card keeps every button inside it on panels as wide as
    // those, a headset's (440) and the desktop's (640, and the sidebar's
    // narrowest, 560): two to a row where they fit, else one. (The panels
    // are tall here, so that every row shows: the width is what counts.)
    // Request browser persistence is a browser's alone, there and in
    // Shortcuts.
    const PERSISTENCE: &str = "Request browser persistence";
    const BACKUPS: [&str; 11] = [
        "Export state backup", "Import state backup", "Export original card 1", "Import original card 1", "Export original card 2",
        "Import original card 2", "Export settings", "Import settings", "Retry pending card writes", PERSISTENCE,
        "Import BIOS (save titles)",
    ];
    use slint::Model;
    for browser in [false, true] {
        ui.set_browser_storage(browser);
        let shortcuts: Vec<String> = (0..ui.component().get_bindings().row_count())
            .filter_map(|i| ui.component().get_bindings().row_data(i)).map(|row| row.name.to_string()).collect();
        assert_eq!(shortcuts.iter().any(|name| name == PERSISTENCE), browser, "Shortcuts {shortcuts:?}");
        let labels: Vec<&str> = BACKUPS.into_iter().filter(|label| browser || *label != PERSISTENCE).collect();
        for (width, scale, pairs) in [
            (640, 1.0, true), (600, 1.0, true), (560, 1.0, false), (880, 2.0, false), (1064, 2.625, false),
            (1064, 2.75, false), (1064, 3.0, false), (344, 1.0, false), (304, 1.0, false), (280, 1.0, false),
        ] {
            ui.resize((width, (1200.0 * scale) as u32), scale);
            ui.component().set_selected_section(5);
            ui.update().unwrap();
            let width = width as f32 / scale;
            let card = element(&ui, "Backups", AccessibleRole::Groupbox);
            let (left, right) = (card.absolute_position().x, card.absolute_position().x + card.size().width);
            assert!(left >= 0.0 && right <= width, "the Backups card lies inside a panel {width} wide: {left}..{right}");
            if !browser {
                assert!(ui.component().get_backup_actions().iter().all(|title| title != PERSISTENCE), "no {PERSISTENCE} natively");
            }
            let mut tops = std::collections::BTreeSet::new();
            for label in &labels {
                let button = element(&ui, label, AccessibleRole::Button);
                let (at, extent) = (button.absolute_position(), button.size());
                assert!(at.x >= left && at.x + extent.width <= right, "{label} lies inside the Backups card ({left}..{right}) on a panel {width} wide: {at:?} {extent:?}");
                tops.insert(at.y as i32);
            }
            let rows = if pairs { labels.len().div_ceil(2) } else { labels.len() };
            assert_eq!(tops.len(), rows, "Backups' rows on a panel {width} wide (browser storage {browser})");
        }
    }
}

#[test]
fn every_section_row_scrolls_into_a_short_sidebar_and_answers_a_click() {
    const SECTIONS: [&str; 10] = ["Audio", "Graphics", "Controls", "Shortcuts", "Time", "Saves", "Gameplay", "Achievements", "Debug", "About"];
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings, (640, 360), 1.0).unwrap();
    let row = |ui: &SettingsUi, label: &str| {
        ElementHandle::find_by_accessible_label(ui.component(), label).find(|e| e.accessible_role() == Some(AccessibleRole::Tab))
    };
    // Desktop windows too short for the sidebar's ten rows.
    for height in [360, 300, 440] {
        ui.resize((640, height), 1.0);
        ui.component().set_selected_section(0);
        ui.update().unwrap();
        let list = element(&ui, "Settings sections", AccessibleRole::TabList);
        let (top, bottom) = (list.absolute_position().y, list.absolute_position().y + list.size().height);
        assert!(list.size().height < 402.0 && list.size().height > list.size().width, "a sidebar too short for ten rows: {:?}", list.size());
        let at_top = |ui: &SettingsUi| row(ui, "Audio").is_some_and(|audio| (audio.absolute_position().y - top - 2.0).abs() < 0.5);
        let at_bottom = |ui: &SettingsUi| {
            row(ui, "About").is_some_and(|about| (about.absolute_position().y + about.size().height - bottom + 2.0).abs() < 0.5)
        };
        // At its top, its bottom edge cuts a row through its middle, where
        // the fade shows, and About lies past it.
        assert!(at_top(&ui), "the sidebar {height} tall starts at its top");
        assert!(row(&ui, "About").is_none(), "About lies below the sidebar {height} tall");
        let cut = SECTIONS.into_iter().filter_map(|label| row(&ui, label)).last().unwrap();
        let shown = bottom - cut.absolute_position().y;
        assert!(
            shown > cut.size().height / 4.0 && shown < cut.size().height * 0.75,
            "the sidebar's bottom edge cuts a row through its middle: {shown} of {}, {height} tall",
            cut.size().height
        );
        // The wheel brings each row in, a click on it chooses it, and the
        // sidebar moves the row chosen clear of its fades (or to an end).
        for (index, label) in SECTIONS.into_iter().enumerate().skip(1) {
            reveal(&mut ui, label);
            let next = row(&ui, label).unwrap();
            let from = next.absolute_position().y.max(top);
            let to = (next.absolute_position().y + next.size().height).min(bottom);
            click(&ui, LogicalPosition::new(next.absolute_position().x + next.size().width / 2.0, (from + to) / 2.0));
            ui.update().unwrap();
            assert_eq!(ui.component().get_selected_section(), index as i32, "{label}, {height} tall");
            let chosen = row(&ui, label).unwrap();
            let (from, to) = (chosen.absolute_position().y, chosen.absolute_position().y + chosen.size().height);
            assert!(from - top >= 28.0 || at_top(&ui), "the {label} row chosen clears the top fade: {from}..{to} in {top}..{bottom}");
            assert!(bottom - to >= 28.0 || at_bottom(&ui), "the {label} row chosen clears the bottom fade: {from}..{to} in {top}..{bottom}");
        }
        // The selection (L1/R1 on a gamepad, the arrow keys) brings its row
        // in from either end.
        ui.component().set_selected_section(0);
        ui.update().unwrap();
        assert!(at_top(&ui) && row(&ui, "About").is_none(), "choosing Audio turns the sidebar back to its top");
        ui.component().set_selected_section(9);
        ui.update().unwrap();
        assert!(at_bottom(&ui) && row(&ui, "Audio").is_none(), "choosing About turns the sidebar to its bottom");
    }
}

#[test]
fn time_toggles_fast_forward_with_a_button_where_the_headset_and_android_smokes_press_it() {
    use xem_settings::{AppAction, AppRequest};
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let acks = Rc::new(Cell::new(0));
    settings.borrow_mut().subscribe({
        let acks = acks.clone();
        move |_| acks.set(acks.get() + 1)
    });
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    // The headset's panel (xem-host xr_play: 440x560 logical at 2.0).
    let mut ui = SettingsUi::new(shared, settings.clone(), (880, 1120), 2.0).unwrap();
    let requests = Rc::new(RefCell::new(Vec::new()));
    ui.on_app_request({ let requests = requests.clone(); move |request| requests.borrow_mut().push(request) });
    ui.update().unwrap();
    section(&mut ui, "Time", 4);
    // As the hosts show a running game's time.
    let status = "29 of 30 seconds available · 184.2 MiB used";
    ui.set_time_status(Some(false), status);
    ui.update().unwrap();
    let toggle = AppRequest::Action(AppAction::ToggleFastForward);
    press(&ui, &element(&ui, "Start fast-forward", AccessibleRole::Button));
    assert_eq!(requests.borrow().as_slice(), [toggle], "the bindings' Toggle fast-forward");
    assert_eq!(acks.get(), 0, "an action, not a setting");
    // The session's state shows: on, the button stops it.
    ui.set_time_status(Some(true), status);
    ui.update().unwrap();
    assert!(ElementHandle::find_by_accessible_label(ui.component(), "Start fast-forward").next().is_none());
    press(&ui, &element(&ui, "Stop fast-forward", AccessibleRole::Button));
    assert_eq!(requests.borrow().as_slice(), [toggle, toggle]);
    assert_eq!(acks.get(), 0);

    // xr-game-smoke.sh's pinches at logical points, the panel opened on
    // Audio: Time (half shown at the strip's edge), then Saves beside it
    // (the strip brings Time to its middle) and Save state and Load state,
    // Time beside Saves, and Start fast-forward.
    ui.set_time_status(Some(false), status);
    ui.component().set_selected_section(0);
    ui.update().unwrap();
    requests.borrow_mut().clear();
    let at = |ui: &mut SettingsUi, x: f32, y: f32| {
        click(ui, LogicalPosition::new(x, y));
        ui.update().unwrap();
    };
    at(&mut ui, 409.0, 98.0);
    assert_eq!(ui.component().get_selected_section(), 4, "the headset smoke's pinch selects Time");
    at(&mut ui, 314.0, 98.0);
    assert_eq!(ui.component().get_selected_section(), 5, "then Saves");
    at(&mut ui, 122.0, 170.0);
    at(&mut ui, 314.0, 170.0);
    at(&mut ui, 126.0, 98.0);
    assert_eq!(ui.component().get_selected_section(), 4, "and Time");
    at(&mut ui, 347.0, 449.0);
    assert_eq!(requests.borrow().as_slice(), [AppRequest::Action(AppAction::SaveState), AppRequest::Action(AppAction::LoadState), toggle]);
    // Its held runs, the panel opened on Audio: a ray's click or a pinch on
    // Time, then its Hold to rewind, held, then the panel hidden mid-hold
    // (xr_play lets go of its pointer then).
    ui.component().set_selected_section(0);
    ui.update().unwrap();
    at(&mut ui, 409.0, 98.0);
    assert_eq!(ui.component().get_selected_section(), 4, "the held runs' click selects Time");
    requests.borrow_mut().clear();
    let hold = LogicalPosition::new(355.0, 352.0);
    ui.dispatch(WindowEvent::PointerMoved { position: hold });
    ui.dispatch(WindowEvent::PointerPressed { position: hold, button: PointerEventButton::Left });
    std::thread::sleep(std::time::Duration::from_millis(400));
    ui.update().unwrap();
    assert_eq!(requests.borrow().as_slice(), [AppRequest::UiRewind(true)], "the headset smoke's ray holds rewind");
    ui.cancel_pointer();
    ui.update().unwrap();
    assert_eq!(requests.borrow().as_slice(), [AppRequest::UiRewind(true), AppRequest::UiRewind(false)], "and the panel hidden lets it go");

    // xr-game.test.mjs's points on its WebXR panel (the canvas's: 640x560
    // with the sidebar): Time, Stop fast-forward (fast-forward on then),
    // and Hold to rewind, held by a controller's select and a pinch.
    ui.resize((640, 560), 1.0);
    ui.component().set_selected_section(0);
    ui.update().unwrap();
    requests.borrow_mut().clear();
    at(&mut ui, 82.0, 254.0);
    assert_eq!(ui.component().get_selected_section(), 4, "the WebXR test's pull selects Time");
    ui.set_time_status(Some(true), status);
    ui.update().unwrap();
    at(&mut ui, 547.0, 376.0);
    let hold = LogicalPosition::new(555.0, 279.0);
    ui.dispatch(WindowEvent::PointerMoved { position: hold });
    ui.dispatch(WindowEvent::PointerPressed { position: hold, button: PointerEventButton::Left });
    ui.update().unwrap();
    ui.dispatch(WindowEvent::PointerReleased { position: hold, button: PointerEventButton::Left });
    ui.update().unwrap();
    assert_eq!(requests.borrow().as_slice(), [toggle, AppRequest::UiRewind(true), AppRequest::UiRewind(false)], "and Stop fast-forward and Hold to rewind");

    // android-smoke.sh's taps on its 1080x2400 screen, where the panel
    // (1064x1470 at 2.625, with the game disc's card) is at 8,465: Time,
    // Stop fast-forward (fast-forward on at 20x then), Hold to rewind
    // (held), Saves, Save state and Load state, Time and Start fast-forward.
    ui.on_import_disc(|| {});
    ui.set_disc_status("Xenogears disc 1 (SLUS-00664)");
    ui.resize((1064, 1470), 2.625);
    ui.component().set_selected_section(0);
    ui.update().unwrap();
    requests.borrow_mut().clear();
    let screen = |x: f32, y: f32| LogicalPosition::new((x - 8.0) / 2.625, (y - 465.0) / 2.625);
    let tap = |ui: &mut SettingsUi, x: f32, y: f32| {
        click(ui, screen(x, y));
        ui.update().unwrap();
    };
    tap(&mut ui, 997.0, 722.0);
    assert_eq!(ui.component().get_selected_section(), 4, "the Android smoke's tap selects Time");
    ui.set_time_status(Some(true), status);
    ui.update().unwrap();
    tap(&mut ui, 829.0, 1644.0);
    // A long press (the narrow form pans under a finger, so a press
    // reaches the button once it has stayed put a moment).
    let hold = screen(850.0, 1389.0);
    ui.dispatch(WindowEvent::PointerMoved { position: hold });
    ui.dispatch(WindowEvent::PointerPressed { position: hold, button: PointerEventButton::Left });
    std::thread::sleep(std::time::Duration::from_millis(400));
    ui.update().unwrap();
    assert_eq!(requests.borrow().last(), Some(&AppRequest::UiRewind(true)), "the Android smoke's long press holds rewind");
    ui.dispatch(WindowEvent::PointerReleased { position: hold, button: PointerEventButton::Left });
    ui.update().unwrap();
    ui.set_time_status(Some(false), status);
    tap(&mut ui, 767.0, 722.0);
    assert_eq!(ui.component().get_selected_section(), 5, "and Saves, beside Time");
    tap(&mut ui, 306.0, 1095.0);
    tap(&mut ui, 764.0, 1095.0);
    tap(&mut ui, 313.0, 722.0);
    assert_eq!(ui.component().get_selected_section(), 4, "and Time, beside Saves");
    tap(&mut ui, 829.0, 1644.0);
    assert_eq!(
        requests.borrow().as_slice(),
        [toggle, AppRequest::UiRewind(true), AppRequest::UiRewind(false), AppRequest::Action(AppAction::SaveState),
            AppRequest::Action(AppAction::LoadState), toggle]
    );
    assert_eq!(acks.get(), 0, "none of them changes a setting");
}

#[test]
fn only_a_failure_shows_the_error_bar_until_a_success_or_dismiss() {
    use xem_settings::SettingChange;
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 560), 1.0).unwrap();
    ui.update().unwrap();
    let bar = |ui: &SettingsUi| ElementHandle::find_by_accessible_label(ui.component(), "Error").next().is_some();
    assert!(!bar(&ui), "no bar while nothing failed");
    // An acknowledged change says nothing.
    settings.borrow_mut().apply(SettingChange::ShowFps(true)).unwrap();
    ui.update().unwrap();
    assert!(!bar(&ui) && ui.component().get_error().is_empty());
    // A refused one says why, until a change succeeds.
    ui.component().invoke_graphics_edited("xr-scale".into(), 401);
    ui.update().unwrap();
    assert!(bar(&ui) && ui.component().get_error().starts_with("Not applied:"), "{}", ui.component().get_error());
    ui.component().invoke_show_fps_edited(false);
    ui.update().unwrap();
    assert!(!bar(&ui), "a success clears it");
    // An operation's failure, until Dismiss or an operation succeeds.
    ui.set_operation_error("Not saved: no space left on device");
    ui.update().unwrap();
    assert!(bar(&ui));
    press(&ui, &element(&ui, "Dismiss", AccessibleRole::Button));
    ui.update().unwrap();
    assert!(!bar(&ui), "Dismiss clears it");
    ui.set_operation_error("Not saved: no space left on device");
    ui.clear_operation_error();
    ui.update().unwrap();
    assert!(!bar(&ui), "so does a success");
    // A disc the game asks for, over the Saves section.
    ui.ask_for_disc(2);
    assert_eq!(ui.component().get_selected_section(), 5, "the Saves section");
    assert!(ui.component().get_error().contains("beside the one the game started from"), "a host without disc import");
    ui.component().set_selected_section(0);
    ui.on_import_disc(|| {});
    ui.ask_for_disc(2);
    assert!(ui.component().get_error().contains("disc 2: import it below"));
    assert_eq!(ui.component().get_selected_section(), 5);
}

#[test]
fn movement_preference_reset_and_binding_cancel_use_the_shared_services() {
    use xem_settings::{AppAction, AppRequest, SettingChange};
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 560), 1.0).unwrap();
    let requests = Rc::new(RefCell::new(Vec::new()));
    ui.on_app_request({ let requests = requests.clone(); move |request| requests.borrow_mut().push(request) });
    ui.on_quit(|| {});
    ui.set_first_person(true);
    ui.update().unwrap();
    let reset = element(&ui, "Reset", AccessibleRole::Button);
    let quit = element(&ui, "Quit", AccessibleRole::Button);
    assert!(reset.absolute_position().x < quit.absolute_position().x);
    press(&ui, &reset);
    assert_eq!(requests.borrow().as_slice(), [AppRequest::Action(AppAction::Reset)]);
    section(&mut ui, "Controls", 2);
    press(&ui, &element(&ui, "Run by default", AccessibleRole::Switch));
    assert!(settings.borrow().settings().run_by_default);
    // The whole list in view: Run's row reads Walk.
    ui.resize((640, 2000), 1.0);
    ui.update().unwrap();
    assert!(ElementHandle::find_by_accessible_label(ui.component(), "Walk (held)").next().is_some());
    let exported = settings.borrow().export();
    let mut reloaded = SettingsService::with_defaults(MemoryStore::default());
    reloaded.import(&exported).unwrap();
    assert!(reloaded.settings().run_by_default);
    settings.borrow_mut().apply(SettingChange::RunByDefault(false)).unwrap();
    assert!(!ui.component().get_run_by_default());
    ui.resize((640, 2000), 1.0);
    ui.update().unwrap();
    assert!(ElementHandle::find_by_accessible_label(ui.component(), "Stop at ledges").next().is_some());
    assert!(ElementHandle::find_by_accessible_label(ui.component(), "Look around in FPV").next().is_some());
    assert!(ElementHandle::find_by_accessible_label(ui.component(), "Hide dialogue (held)").next().is_some(), "Select held over a dialogue hides it");
    assert!(ElementHandle::find_by_accessible_label(ui.component(), "Drag").next().is_none(), "no touch controls, no drag");
    ui.set_first_person_touch(true);
    ui.update().unwrap();
    assert!(ElementHandle::find_by_accessible_label(ui.component(), "Drag").next().is_some(), "a touch screen lists the drag among the looks");
    // A headset lists its own: the underhand grab and the controllers'
    // Back (their right stick's click) toggle, the head and the right stick
    // look, within its panel's 440 logical pixels.
    let listed = |ui: &SettingsUi, label: &str| ElementHandle::find_by_accessible_label(ui.component(), label).next().is_some();
    assert!(!listed(&ui, "Underhand grab") && !listed(&ui, "Head"));
    ui.set_first_person_headset(true);
    ui.resize((440, 2000), 1.0);
    ui.update().unwrap();
    assert!(listed(&ui, "Underhand grab") && listed(&ui, "Right stick click"), "a headset lists its toggles");
    assert!(listed(&ui, "Head"), "and the head among its looks");
    assert!(listed(&ui, "Hide dialogue (held)"), "and its Back held over a dialogue");
    assert!(!listed(&ui, "R3") && !listed(&ui, "Arrows") && !listed(&ui, "Drag"), "and none of the flat hosts' inputs");
    for label in ["Underhand grab", "Right stick click", "Head", "Hide dialogue (held)"] {
        let key = element(&ui, label, AccessibleRole::Text);
        let (at, size) = (key.absolute_position(), key.size());
        assert!(at.x >= 0.0 && at.x + size.width <= 440.0, "{label} at {at:?} {size:?} fits the headset's panel");
    }
    ui.set_first_person_headset(false);
    ui.resize((640, 2000), 1.0);
    ui.update().unwrap();
    assert!(listed(&ui, "R3") && listed(&ui, "Arrows") && !listed(&ui, "Underhand grab"), "out of the headset, the flat hosts' again");
    // A binding stopped while it listens binds nothing: the host's Escape
    // (a key held meanwhile stays taken until let go), or its field pressed
    // again.
    let saved = settings.borrow().settings().clone();
    press(&ui, &element(&ui, "Bind Up", AccessibleRole::Button));
    assert!(ui.listening());
    assert!(ui.listen_key("KeyQ", true));
    assert!(ui.cancel_dialog() && !ui.listening());
    assert!(ui.listen_key("KeyQ", false), "Q's release is the binding's");
    assert!(!ui.listen_key("KeyQ", false) && !ui.listen_key("KeyQ", true), "and no more once let go");
    // Pressed again (by its default action, as Return or a gamepad's South
    // press it; a mouse's click there would bind that button), it stops.
    let up = element(&ui, "Bind Up", AccessibleRole::Button);
    up.invoke_accessible_default_action();
    assert!(ui.listening());
    up.invoke_accessible_default_action();
    assert!(!ui.listening(), "pressed again, it stops");
    assert_eq!(*settings.borrow().settings(), saved, "nothing bound");
    section(&mut ui, "Shortcuts", 3);
    press(&ui, &element(&ui, "Bind Save state", AccessibleRole::Button));
    assert!(ui.listening());
    section(&mut ui, "Controls", 2);
    assert!(!ui.listening(), "another section stops it");
    assert_eq!(*settings.borrow().settings(), saved);
    section(&mut ui, "Graphics", 1);
    for removed in ["Cull back faces", "Cull at the screen's edges", "How the game is drawn and shown."] {
        assert!(ElementHandle::find_by_accessible_label(ui.component(), removed).next().is_none(), "{removed}");
    }
}

#[test]
fn settings_choices_are_relevant_and_wheel_does_not_change_dropdowns() {
    use xem_settings::{Scale, SettingChange};
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 2000), 1.0).unwrap();
    ui.update().unwrap();
    section(&mut ui, "Graphics", 1);
    let shown = |ui: &SettingsUi, label: &str| ElementHandle::find_by_accessible_label(ui.component(), label).next().is_some();
    for (profile, resolution, quality) in [(0, true, false), (1, true, true), (2, false, false), (3, true, true)] {
        ui.component().invoke_graphics_edited("profile".into(), profile);
        ui.update().unwrap();
        assert_eq!(shown(&ui, "Internal resolution"), resolution, "resolution for profile {profile}");
        assert_eq!(shown(&ui, "HD-2D quality"), quality, "HD-2D quality for profile {profile}");
        assert!(!shown(&ui, "Characters keep moving"));
    }
    // The Look card's last row: the party's full-resolution sprites in
    // large-scale fields, through the settings service.
    let switch = element(&ui, "Full-resolution sprites in large-scale areas", AccessibleRole::Switch);
    let look = element(&ui, "Look", AccessibleRole::Groupbox);
    let quality = element(&ui, "HD-2D quality", AccessibleRole::Combobox);
    let (top, bottom) = (look.absolute_position().y, look.absolute_position().y + look.size().height);
    assert!(switch.absolute_position().y > quality.absolute_position().y + quality.size().height, "below the card's other rows");
    assert!(switch.absolute_position().y > top && switch.absolute_position().y + switch.size().height < bottom, "inside the card");
    assert!(!settings.borrow().settings().graphics.full_size_sprites, "off by default");
    press(&ui, &switch);
    assert!(settings.borrow().settings().graphics.full_size_sprites);
    // High Framerate (interpolation) decides the presentation's rate: no
    // choice of it. Widescreen beside it widens the framing.
    assert!(!shown(&ui, "Presentation rate") && !shown(&ui, "Presentation"));
    assert!(!shown(&ui, "Interpolate motion") && !shown(&ui, "Wider framing"), "their old names");
    press(&ui, &element(&ui, "High Framerate", AccessibleRole::Switch));
    assert!(!settings.borrow().settings().graphics.game_paced(), "interpolated: every display refresh");
    press(&ui, &element(&ui, "High Framerate", AccessibleRole::Switch));
    assert!(settings.borrow().settings().graphics.game_paced(), "not: the game's frames");
    press(&ui, &element(&ui, "Widescreen", AccessibleRole::Switch));
    assert!(settings.borrow().settings().graphics.widescreen);
    // Headings stand above their cards, outside them.
    for (name, index, headings) in [
        ("Graphics", 1, [("Texture Filtering", "Filtering"), ("VR", "Headset")]),
        ("Controls", 2, [("VR / Touchscreen", "Headsets and touch screens"), ("Global", "App keys and views")]),
        ("Time", 4, [("Rewind", "Rewind"), ("Fast-Forward", "Fast-forward")]),
    ] {
        section(&mut ui, name, index);
        for (heading, card) in headings {
            heading_above(&ui, heading, card);
        }
    }
    section(&mut ui, "Graphics", 1);

    // Every dropdown remains unchanged by the wheel, even after gaining focus.
    // The widget lets the containing panel or open menu scroll instead.
    for (section_name, section_index, label) in [
        ("Graphics", 1, "Scale"), ("Graphics", 1, "Graphics profile"),
        ("Graphics", 1, "Internal resolution"), ("Graphics", 1, "HD-2D quality"),
        ("Controls", 2, "Headset pointer"),
    ] {
        section(&mut ui, section_name, section_index);
        let dropdown = element(&ui, label, AccessibleRole::Combobox);
        let before = settings.borrow().settings().clone();
        press(&ui, &dropdown);
        ui.update().unwrap();
        assert_eq!(dropdown.accessible_expanded(), Some(true));
        let selected = dropdown.accessible_value().unwrap();
        let menu_item = element(&ui, &selected, AccessibleRole::ListItem);
        menu_item.scroll(0.0, -120.0);
        menu_item.scroll(0.0, 120.0);
        assert_eq!(*settings.borrow().settings(), before, "wheel in {label} menu");
        key(&ui, xem_ui::Key::Escape);
        ui.update().unwrap();
        assert_eq!(dropdown.accessible_expanded(), Some(false));
        let at = dropdown.absolute_position();
        let position = LogicalPosition::new(at.x + dropdown.size().width / 2.0, at.y + dropdown.size().height / 2.0);
        for delta_y in [-120.0, 120.0] {
            ui.dispatch(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y });
            ui.update().unwrap();
        }
        assert_eq!(*settings.borrow().settings(), before, "wheel over {label}");
    }

    // Mouse selection and arrow keys still go through the settings service.
    section(&mut ui, "Graphics", 1);
    let dropdown = element(&ui, "Scale", AccessibleRole::Combobox);
    press(&ui, &dropdown);
    key(&ui, xem_ui::Key::DownArrow);
    key(&ui, xem_ui::Key::Return);
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().presentation.scale, Scale::Integer);
    press(&ui, &dropdown);
    ui.update().unwrap();
    // Use real window events: the mock click helper advances a fake clock,
    // whereas this shared-GPU platform uses the host's monotonic clock.
    let at = dropdown.absolute_position();
    click(&ui, LogicalPosition::new(at.x + 40.0, at.y + dropdown.size().height + 4.0 + 4.0 + 2.0 * 32.0 + 16.0));
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().presentation.scale, Scale::Stretch);
    for key_name in [xem_ui::Key::Home, xem_ui::Key::End] {
        key(&ui, key_name);
        assert_eq!(settings.borrow().settings().presentation.scale, Scale::Stretch, "Home/End do not edit dropdowns");
    }
    key(&ui, xem_ui::Key::Tab);
    key(&ui, xem_ui::Key::UpArrow);
    assert_eq!(settings.borrow().settings().presentation.scale, Scale::Stretch, "Tab leaves the closed dropdown");

    // Force 4:3 disables the Widescreen switch, showing wider framing off;
    // neither the switch nor its row changes a setting, and with Force 4:3
    // off again the choice frames the picture wider again.
    let widescreen = |ui: &SettingsUi| element(ui, "Widescreen", AccessibleRole::Switch);
    let graphics = || settings.borrow().settings().graphics;
    assert!(graphics().widened(), "on from above");
    let force = element(&ui, "Force 4:3", AccessibleRole::Switch);
    assert_eq!(force.accessible_checked(), Some(false), "off by default");
    press(&ui, &force);
    ui.update().unwrap();
    assert!(graphics().force_4x3 && graphics().widescreen && !graphics().widened(), "4:3 frames without Widescreen, its choice kept");
    assert_eq!((widescreen(&ui).accessible_checked(), widescreen(&ui).accessible_enabled()), (Some(false), Some(false)));
    let revision = settings.borrow().revision();
    press(&ui, &widescreen(&ui));
    press(&ui, &element(&ui, "Widescreen", AccessibleRole::Text));
    ui.update().unwrap();
    assert_eq!(settings.borrow().revision(), revision, "the disabled switch and its row change nothing");
    press(&ui, &force);
    ui.update().unwrap();
    assert!(!graphics().force_4x3 && graphics().widened(), "off again, Widescreen frames the picture wider again");
    assert_eq!((widescreen(&ui).accessible_checked(), widescreen(&ui).accessible_enabled()), (Some(true), Some(true)));

    section(&mut ui, "Controls", 2);
    // The cursor hides over an idle game by default; the switch turns it off.
    let hide = element(&ui, "Hide the cursor when the mouse is idle", AccessibleRole::Switch);
    assert_eq!(hide.accessible_checked(), Some(true));
    press(&ui, &hide);
    assert!(!settings.borrow().settings().hide_idle_cursor);
    press(&ui, &hide);
    assert!(settings.borrow().settings().hide_idle_cursor);
    assert!(!shown(&ui, "Mouse sensitivity"));
    press(&ui, &element(&ui, "Turn the camera with the mouse", AccessibleRole::Switch));
    ui.update().unwrap();
    let sensitivity = element(&ui, "Mouse sensitivity", AccessibleRole::Slider);
    assert_eq!(sensitivity.accessible_value().as_deref(), Some("50"));
    press(&ui, &sensitivity);
    assert_eq!(settings.borrow().settings().mouse_sensitivity, 105);
    settings.borrow_mut().apply(SettingChange::MouseSensitivity(75)).unwrap();
    assert_eq!(ui.component().get_mouse_sensitivity(), 75);
    // The deadzone beside it, in pixels of motion.
    let deadzone = element(&ui, "Mouse deadzone", AccessibleRole::Slider);
    assert_eq!(deadzone.accessible_value().as_deref(), Some("40"));
    press(&ui, &deadzone);
    assert_eq!(settings.borrow().settings().mouse_deadzone, 50);
    settings.borrow_mut().apply(SettingChange::MouseDeadzone(3)).unwrap();
    assert_eq!(ui.component().get_mouse_deadzone(), 3);
    press(&ui, &element(&ui, "Turn the camera with the mouse", AccessibleRole::Switch));
    ui.update().unwrap();
    assert!(!shown(&ui, "Mouse sensitivity"));
    assert!(!shown(&ui, "Mouse deadzone"));
    assert_eq!((settings.borrow().settings().mouse_sensitivity, settings.borrow().settings().mouse_deadzone), (75, 3));

    ui.resize((640, 560), 1.0);
    section(&mut ui, "Graphics", 1);
    let dropdown = element(&ui, "Scale", AccessibleRole::Combobox);
    press(&ui, &dropdown);
    key(&ui, xem_ui::Key::Escape);
    ui.update().unwrap();
    let before_y = dropdown.absolute_position().y;
    let before = settings.borrow().settings().clone();
    dropdown.scroll(0.0, -120.0);
    ui.update().unwrap();
    assert!(dropdown.absolute_position().y < before_y, "wheel over a focused dropdown scrolls the containing panel");
    assert_eq!(*settings.borrow().settings(), before);
}

/// The touch controls' opacity: a slider under Touch controls in the
/// Controls section's VR / Touchscreen card, through the settings service,
/// from 10% to 100% in steps of 5.
#[test]
fn the_touch_controls_opacity_is_a_slider_under_touch_controls_through_the_settings_service() {
    use xem_settings::{Assisted, MAX_TOUCH_OPACITY, MIN_TOUCH_OPACITY, SettingChange};
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 2000), 1.0).unwrap();
    ui.update().unwrap();
    section(&mut ui, "Controls", 2);
    let shown = |ui: &SettingsUi, label: &str| ElementHandle::find_by_accessible_label(ui.component(), label).next().is_some();
    let opacity = || settings.borrow().settings().assisted.touch_opacity;
    let slider = element(&ui, "Touch controls opacity", AccessibleRole::Slider);
    assert_eq!((slider.accessible_value().as_deref(), opacity()), (Some("100"), MAX_TOUCH_OPACITY), "as designed by default");
    assert_eq!((slider.accessible_value_minimum(), slider.accessible_value_maximum()), (Some(f32::from(MIN_TOUCH_OPACITY)), Some(f32::from(MAX_TOUCH_OPACITY))), "the setting's range");
    // In the VR / Touchscreen card, under the Touch controls switch and
    // above Reduce transparency, with its value beside its name.
    let card = element(&ui, "Headsets and touch screens", AccessibleRole::Groupbox);
    let toggle = element(&ui, "Touch controls", AccessibleRole::Switch);
    let solid = element(&ui, "Reduce transparency", AccessibleRole::Switch);
    let (top, bottom) = (card.absolute_position().y, card.absolute_position().y + card.size().height);
    let y = slider.absolute_position().y;
    assert!(y > top && y + slider.size().height < bottom, "inside the card");
    assert!(y > toggle.absolute_position().y + toggle.size().height && y + slider.size().height < solid.absolute_position().y, "between Touch controls and Reduce transparency");
    element(&ui, "Touch controls opacity", AccessibleRole::Text);
    element(&ui, "100%", AccessibleRole::Text);
    // A press at its middle: 55%, through the service; the rest of the
    // block stays.
    let before = settings.borrow().settings().assisted;
    press(&ui, &slider);
    assert_eq!(settings.borrow().settings().assisted, Assisted { touch_opacity: 55, ..before });
    ui.update().unwrap();
    element(&ui, "55%", AccessibleRole::Text);
    // The arrow keys (a gamepad's left and right) step it by 5, to its ends
    // and no further.
    key(&ui, xem_ui::Key::LeftArrow);
    assert_eq!(opacity(), 50);
    for _ in 0..12 {
        key(&ui, xem_ui::Key::LeftArrow);
    }
    assert_eq!(opacity(), MIN_TOUCH_OPACITY, "never invisible");
    key(&ui, xem_ui::Key::RightArrow);
    assert_eq!(opacity(), 15);
    // A change made elsewhere (an agent's, another host's) shows on it.
    settings.borrow_mut().apply(SettingChange::Assisted(Assisted { touch_opacity: 80, ..before })).unwrap();
    assert_eq!(ui.component().get_assist_touch_opacity(), 80.0);
    ui.update().unwrap();
    assert_eq!(element(&ui, "Touch controls opacity", AccessibleRole::Slider).accessible_value().as_deref(), Some("80"));
    // An edit outside the range is brought into it.
    ui.component().invoke_assist_edited("touch-opacity".into(), 0);
    assert_eq!(opacity(), MIN_TOUCH_OPACITY);
    ui.component().invoke_assist_edited("touch-opacity".into(), 250);
    assert_eq!(opacity(), MAX_TOUCH_OPACITY);
    settings.borrow_mut().apply(SettingChange::Assisted(Assisted { touch_opacity: 80, ..before })).unwrap();
    // Without touch controls there is nothing to make opaque: the slider
    // goes, its value kept for when they come back.
    press(&ui, &toggle);
    ui.update().unwrap();
    assert!(!settings.borrow().settings().assisted.touch_controls && !shown(&ui, "Touch controls opacity"));
    assert_eq!(opacity(), 80);
    press(&ui, &element(&ui, "Touch controls", AccessibleRole::Switch));
    ui.update().unwrap();
    assert_eq!(element(&ui, "Touch controls opacity", AccessibleRole::Slider).accessible_value().as_deref(), Some("80"));
}

#[test]
fn shortcuts_list_toggle_first_person_view_with_its_key_and_chord_and_rebind_it_through_the_service() {
    use slint::Model;
    use xem_settings::{AppAction, AppBinding};
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 2000), 1.0).unwrap();
    ui.update().unwrap();
    section(&mut ui, "Shortcuts", 3);
    let tokens = |ui: &SettingsUi, name: &str| -> Vec<String> {
        let row = ui.component().get_bindings().iter().find(|row| row.name == name).expect("listed");
        row.tokens.iter().map(|token| token.to_string()).collect()
    };
    assert_eq!(tokens(&ui, "Toggle first-person view"), ["V", "Back+R1"], "its key and chord on the row");
    // Rebound through the settings service, as every shortcut is: its
    // field listens, and takes the key pressed.
    press(&ui, &element(&ui, "Bind Toggle first-person view", AccessibleRole::Button));
    assert!(ui.listen_key("KeyG", true) && ui.listen_key("KeyG", false));
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().app_bindings[&AppAction::ToggleFirstPerson], AppBinding::parse("KeyG", "Back+R1"));
    assert_eq!(tokens(&ui, "Toggle first-person view"), ["G", "Back+R1"]);
    // A chord another shortcut holds moves here, and the note says so.
    press(&ui, &element(&ui, "Bind Toggle first-person view", AccessibleRole::Button));
    assert!(ui.listen_key("F5", true) && ui.listen_key("F5", false));
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().app_bindings[&AppAction::ToggleFirstPerson], AppBinding::parse("F5", "Back+R1"));
    assert_eq!(settings.borrow().settings().app_bindings[&AppAction::SaveState], AppBinding::parse("", "Back+South"));
    assert_eq!(ui.component().get_binding_note().as_str(), "F5 no longer does Save state.");
    element(&ui, "F5 no longer does Save state.", AccessibleRole::Text);
}

#[test]
fn binding_fields_listen_for_keys_mouse_buttons_and_chords_and_tokens_remove_them() {
    use xem_settings::{AppAction, AppBinding, GameAction, GameBinding};
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 2400), 1.0).unwrap();
    ui.update().unwrap();
    section(&mut ui, "Controls", 2);
    let play = |action| settings.borrow().settings().game_bindings.play[&action].clone();
    let shown = |ui: &SettingsUi, label: &str| ElementHandle::find_by_accessible_label(ui.component(), label).next().is_some();
    // Each input a token: keys as keycaps, gamepad inputs and mouse buttons in words.
    for token in ["Up: W", "Up: Up", "Up: Left stick up", "Confirm, talk: E", "Confirm, talk: \\", "Confirm, talk: South", "Confirm, talk: Click", "Run (held): Left Shift"] {
        assert!(shown(&ui, token), "{token}");
    }

    // A key: the field listens (saying so), and takes the key once let go.
    let field = element(&ui, "Bind Jump", AccessibleRole::Button);
    press(&ui, &field);
    ui.update().unwrap();
    assert!(ui.listening());
    assert!(field.accessible_value().is_some_and(|value| value.starts_with("Press an input")), "{:?}", field.accessible_value());
    assert!(shown(&ui, "Press a key, a gamepad button or a stick direction, or click the field with a mouse button. Esc cancels."));
    assert!(ui.listen_key("F1", true) && ui.listen_key("F1", false), "a key no binding names is taken and ignored");
    assert!(ui.listening());
    assert!(ui.listen_key("KeyJ", true) && ui.listening(), "held, it waits");
    assert!(ui.listen_key("KeyJ", false) && !ui.listening());
    ui.update().unwrap();
    assert_eq!(play(GameAction::Jump), GameBinding::parse("Space KeyJ", "North", ""));
    assert!(shown(&ui, "Jump: J"));

    // Another action's key moves here; the note says which lost it.
    press(&ui, &element(&ui, "Bind Jump", AccessibleRole::Button));
    assert!(ui.listen_key("KeyE", true) && ui.listen_key("KeyE", false));
    ui.update().unwrap();
    assert_eq!(play(GameAction::Jump).keyboard, ["Space", "KeyJ", "KeyE"]);
    assert_eq!(play(GameAction::Confirm).keyboard, ["Backslash"]);
    assert!(shown(&ui, "E no longer plays Confirm, talk."));

    // A mouse's button pressed on the listening field binds it; a
    // finger's tap there stops the listening instead.
    let field = element(&ui, "Bind Jump", AccessibleRole::Button);
    press(&ui, &field);
    let (at, size) = (field.absolute_position(), field.size());
    let middle = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    ui.dispatch(WindowEvent::PointerPressed { position: middle, button: PointerEventButton::Right });
    ui.dispatch(WindowEvent::PointerReleased { position: middle, button: PointerEventButton::Right });
    ui.update().unwrap();
    assert!(!ui.listening());
    assert_eq!(play(GameAction::Jump).mouse, ["MouseRight"]);
    assert_eq!(play(GameAction::Cancel).mouse, Vec::<String>::new(), "Cancel's right-click moved");
    ui.set_pointer_touch(true);
    let field = element(&ui, "Bind Jump", AccessibleRole::Button);
    press(&ui, &field);
    assert!(ui.listening());
    press(&ui, &field);
    assert!(!ui.listening(), "the tap stopped it");
    assert_eq!(play(GameAction::Jump).mouse, ["MouseRight"], "and bound nothing");
    ui.set_pointer_touch(false);

    // A token's × removes its input; so does its default action, and
    // Delete on it with the focus there (the focus then on its field).
    let token = element(&ui, "Jump: Right-click", AccessibleRole::Button);
    let (at, size) = (token.absolute_position(), token.size());
    click(&ui, LogicalPosition::new(at.x + size.width - 10.0, at.y + size.height / 2.0));
    ui.update().unwrap();
    assert_eq!(play(GameAction::Jump).mouse, Vec::<String>::new());
    element(&ui, "Jump: J", AccessibleRole::Button).invoke_accessible_default_action();
    ui.update().unwrap();
    assert_eq!(play(GameAction::Jump).keyboard, ["Space", "KeyE"]);
    assert!(!shown(&ui, "Jump: J"));

    // A shortcut takes the keys held together.
    section(&mut ui, "Shortcuts", 3);
    press(&ui, &element(&ui, "Bind Reset", AccessibleRole::Button));
    assert!(shown(&ui, "Hold the keys, or the gamepad buttons, of the shortcut together, then let go. Esc cancels."));
    for (key, down) in [("ControlLeft", true), ("KeyR", true), ("KeyR", false)] {
        assert!(ui.listen_key(key, down));
        assert!(ui.listening(), "until every key is let go");
    }
    assert!(ui.listen_key("ControlLeft", false) && !ui.listening());
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().app_bindings[&AppAction::Reset], AppBinding::parse("ControlLeft+KeyR", ""));
    assert!(shown(&ui, "Reset: Ctrl+R"));
    element(&ui, "Save state: Back+South", AccessibleRole::Button).invoke_accessible_default_action();
    ui.update().unwrap();
    assert_eq!(settings.borrow().settings().app_bindings[&AppAction::SaveState], AppBinding::parse("F5", ""));
}

#[test]
fn debug_controls_submit_kernel_operations_and_developer_room() {
    use xem_settings::{AppRequest, DebugRequest};
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings, (640, 2600), 1.0).unwrap();
    let requests = Rc::new(RefCell::new(Vec::new()));
    ui.on_app_request({ let requests = requests.clone(); move |request| requests.borrow_mut().push(request) });
    ui.update().unwrap();
    section(&mut ui, "Debug", 8);
    press(&ui, &element(&ui, "Go to developer room", AccessibleRole::Button));
    assert!(requests.borrow().is_empty(), "Debug needs a game session");
    ui.set_debug_status(true, false, "");
    ui.component().set_debug_map(22);
    ui.component().set_debug_entry(4);
    ui.component().set_debug_menu(3);
    ui.component().set_debug_parameter(2);
    ui.component().set_debug_movie(5);
    ui.component().set_debug_movie_kind(1);
    ui.update().unwrap();
    for label in ["Debug party member 3", "Debug Gear 3"] {
        press(&ui, &element(&ui, label, AccessibleRole::Combobox));
        key(&ui, xem_ui::Key::DownArrow);
        key(&ui, xem_ui::Key::Return);
        ui.update().unwrap();
    }
    for (label, expected) in [
        ("Start field test", DebugRequest::Field { map: 22, entry: 4 }),
        ("Go to developer room", DebugRequest::Field { map: 0, entry: 0 }),
        ("Start battle test", DebugRequest::Battle { formation: 3, file: 0, party: [0, 1, 3], gears: [0, 0, 1] }),
        ("Start world map test", DebugRequest::Worldmap),
        ("Start Battling", DebugRequest::Battling),
        ("Open test menu", DebugRequest::Menu { screen: 3, parameter: 2 }),
        ("Play test movie", DebugRequest::Movie { movie: 5, kind: 1 }),
    ] {
        press(&ui, &element(&ui, label, AccessibleRole::Button));
        assert_eq!(requests.borrow_mut().pop(), Some(AppRequest::Debug(expected)), "{label}");
    }
    ui.set_debug_status(true, true, "Starting debug test…");
    ui.update().unwrap();
    press(&ui, &element(&ui, "Go to developer room", AccessibleRole::Button));
    assert!(requests.borrow().is_empty(), "pending operations disable the launch controls");
}

/// The first gamepad as the hosts poll it while the panel shows: the
/// standard buttons held (South 0, East 1, West 2, L1 4, R1 5, Back 8,
/// the pad's Up 12, Down 13, Left 14, Right 15), a poll every 16 ms.
struct Gamepad {
    now: std::time::Duration,
}

impl Gamepad {
    fn poll(&mut self, ui: &SettingsUi, held: &[usize]) {
        let mut pressed = [0u8; 16];
        for &button in held {
            pressed[button] = 1;
        }
        ui.gamepad(&pressed, &[0.0; 4], self.now);
        self.now += std::time::Duration::from_millis(16);
    }

    fn press(&mut self, ui: &SettingsUi, button: usize) {
        self.poll(ui, &[button]);
        self.poll(ui, &[]);
    }
}

#[test]
fn a_gamepad_moves_through_the_panel_changes_its_settings_and_closes_it() {
    use xem_settings::{AppAction, AppBinding, AppRequest, AudioOutput, Scale};
    const SOUTH: usize = 0;
    const EAST: usize = 1;
    const WEST: usize = 2;
    const L1: usize = 4;
    const R1: usize = 5;
    const BACK: usize = 8;
    const UP: usize = 12;
    const DOWN: usize = 13;
    const LEFT: usize = 14;
    const RIGHT: usize = 15;
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 560), 1.0).unwrap();
    let closed = Rc::new(Cell::new(0));
    ui.on_close({ let closed = closed.clone(); move || closed.set(closed.get() + 1) });
    ui.on_quit(|| {});
    let requests = Rc::new(RefCell::new(Vec::new()));
    ui.on_app_request({ let requests = requests.clone(); move |request| requests.borrow_mut().push(request) });
    ui.update().unwrap();
    let volume = || settings.borrow().settings().master_volume;
    let mut pad = Gamepad { now: std::time::Duration::ZERO };

    // What is held as the panel shows is no press: the first poll only looks.
    pad.poll(&ui, &[DOWN]);
    pad.poll(&ui, &[]);
    assert_eq!(volume(), 80);
    // The first press puts the focus on the section's first control, Master
    // volume, and does nothing else; left and right then move its slider.
    pad.press(&ui, DOWN);
    assert_eq!(volume(), 80, "the first press only shows where the focus is");
    pad.press(&ui, RIGHT);
    assert_eq!(volume(), 85);
    pad.press(&ui, LEFT);
    pad.press(&ui, LEFT);
    assert_eq!(volume(), 75);
    // Held, a direction repeats after 0.4 s, then every 80 ms.
    for _ in 0..36 {
        pad.poll(&ui, &[RIGHT]);
    }
    pad.poll(&ui, &[]);
    assert_eq!(volume(), 75 + 5 * 4, "a press and three repeats while held for 560 ms");
    // Down goes on to Sound mode, whose options left and right choose.
    pad.press(&ui, DOWN);
    assert_eq!(settings.borrow().settings().audio_output, AudioOutput::Stereo);
    pad.press(&ui, RIGHT);
    assert_eq!(settings.borrow().settings().audio_output, AudioOutput::Wide);
    pad.press(&ui, UP);
    pad.press(&ui, LEFT);
    assert_eq!(volume(), 90, "up goes back to the slider");

    // R1 and L1 change sections (round from the last to the first), onto
    // the new section's first control.
    pad.press(&ui, R1);
    ui.update().unwrap();
    assert_eq!(ui.component().get_selected_section(), 1);
    pad.press(&ui, DOWN);
    let scale = || settings.borrow().settings().presentation.scale;
    assert_eq!(scale(), Scale::Fit);
    // A closed dropdown steps with left and right; South opens its list,
    // where up and down choose and South or East closes it.
    pad.press(&ui, RIGHT);
    assert_eq!(scale(), Scale::Integer);
    let dropdown = element(&ui, "Scale", AccessibleRole::Combobox);
    pad.press(&ui, SOUTH);
    ui.update().unwrap();
    assert_eq!(dropdown.accessible_expanded(), Some(true));
    pad.press(&ui, DOWN);
    assert_eq!(scale(), Scale::Stretch);
    pad.press(&ui, LEFT);
    pad.press(&ui, SOUTH);
    ui.update().unwrap();
    assert_eq!(dropdown.accessible_expanded(), Some(false));
    assert_eq!(scale(), Scale::Stretch, "left and right leave an open list alone");
    pad.press(&ui, SOUTH);
    pad.press(&ui, UP);
    pad.press(&ui, EAST);
    ui.update().unwrap();
    assert_eq!((dropdown.accessible_expanded(), scale()), (Some(false), Scale::Integer));
    assert_eq!(closed.get(), 0, "East closed the list, not the panel");
    // Below it, Force 4:3; South presses a switch.
    pad.press(&ui, DOWN);
    pad.press(&ui, DOWN);
    pad.press(&ui, DOWN);
    pad.press(&ui, SOUTH);
    assert!(settings.borrow().settings().presentation.show_fps);
    pad.press(&ui, L1);
    pad.press(&ui, L1);
    assert_eq!(ui.component().get_selected_section(), 9, "L1 from the first section goes to the last");

    // Shortcuts: each token a stop, then its row's field. South on a field
    // listens, every button then the binding's: the standard buttons
    // pressed together, once all are let go.
    for _ in 0..6 {
        pad.press(&ui, L1);
    }
    ui.update().unwrap();
    assert_eq!(ui.component().get_selected_section(), 3);
    // On Save state's F5, then its Back+South, then its field.
    pad.press(&ui, DOWN);
    pad.press(&ui, DOWN);
    pad.poll(&ui, &[SOUTH]);
    assert!(ui.listening());
    pad.poll(&ui, &[]);
    pad.poll(&ui, &[L1]);
    pad.poll(&ui, &[L1, WEST]);
    pad.poll(&ui, &[WEST]);
    assert!(ui.listening(), "until every button is let go");
    pad.poll(&ui, &[]);
    assert!(!ui.listening());
    assert_eq!(settings.borrow().settings().app_bindings[&AppAction::SaveState], AppBinding::parse("F5", "L1+West"));
    // Up to that chord's token: South removes it, the focus going back to
    // the row's field, where South listens again.
    pad.press(&ui, UP);
    pad.press(&ui, SOUTH);
    assert_eq!(settings.borrow().settings().app_bindings[&AppAction::SaveState], AppBinding::parse("F5", ""));
    pad.press(&ui, SOUTH);
    assert!(ui.listening(), "South on its field");
    // East is the binding's too while it listens; the host's Escape stops it.
    pad.poll(&ui, &[EAST]);
    assert_eq!(closed.get(), 0);
    assert!(ui.cancel_dialog());
    pad.poll(&ui, &[]);
    assert_eq!(settings.borrow().settings().app_bindings[&AppAction::SaveState], AppBinding::parse("F5", ""), "it bound nothing");
    // Back begins the app's chords: the panel takes nothing while it is held.
    pad.poll(&ui, &[BACK]);
    pad.poll(&ui, &[BACK, EAST]);
    pad.poll(&ui, &[]);
    assert_eq!(closed.get(), 0);
    pad.press(&ui, EAST);
    assert_eq!(closed.get(), 1);

    // Hidden and shown again, the first press enters the section anew.
    ui.cancel_pointer();
    pad.poll(&ui, &[]);
    pad.press(&ui, R1);
    ui.update().unwrap();
    assert_eq!(ui.component().get_selected_section(), 4);
    // Time: a number box steps with left and right, and South holds Hold to
    // rewind as long as it is held.
    pad.press(&ui, DOWN);
    pad.press(&ui, RIGHT);
    assert_eq!(settings.borrow().settings().rewind_interval_seconds, 2);
    pad.press(&ui, LEFT);
    assert_eq!(settings.borrow().settings().rewind_interval_seconds, 1);
    pad.press(&ui, DOWN);
    pad.press(&ui, DOWN);
    requests.borrow_mut().clear();
    pad.poll(&ui, &[SOUTH]);
    pad.poll(&ui, &[SOUTH]);
    assert_eq!(requests.borrow().as_slice(), [AppRequest::UiRewind(true)]);
    pad.poll(&ui, &[]);
    assert_eq!(requests.borrow().as_slice(), [AppRequest::UiRewind(true), AppRequest::UiRewind(false)]);

    // The quit question: East keeps playing.
    ui.component().set_quit_confirming(true);
    ui.update().unwrap();
    pad.press(&ui, EAST);
    assert!(!ui.component().get_quit_confirming());
    assert_eq!(closed.get(), 1);
}

#[test]
fn achievements_sign_in_and_out_go_through_the_host() {
    use xem_ui::{AchievementsAccount, AchievementsRequest, AchievementsView};
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 900), 1.0).unwrap();
    ui.update().unwrap();
    // A browser's panel: why it has no RetroAchievements, and no sign-in.
    section(&mut ui, "Achievements", 7);
    assert!(ElementHandle::find_by_accessible_label(ui.component(), "RetroAchievements user name").next().is_none());
    assert!(ElementHandle::find_by_accessible_label(ui.component(), "RetroAchievements").next().is_some());

    // A native host's: the account's fields, typed into, then Sign in.
    let requests = Rc::new(RefCell::new(Vec::new()));
    ui.set_achievements_offered(true);
    ui.on_achievements_request({ let requests = requests.clone(); move |request| requests.borrow_mut().push(request) });
    ui.update().unwrap();
    for (field, text) in [("RetroAchievements user name", "Player"), ("RetroAchievements password", "secret")] {
        press(&ui, &element(&ui, field, AccessibleRole::TextInput));
        ui.update().unwrap();
        assert!(ui.text_editor_focused(), "typing in {field} keeps the app's keys from the bindings");
        for letter in text.chars() {
            ui.dispatch(WindowEvent::KeyPressed { text: letter.to_string().into() });
            ui.dispatch(WindowEvent::KeyReleased { text: letter.to_string().into() });
        }
    }
    press(&ui, &element(&ui, "Sign in", AccessibleRole::Button));
    ui.update().unwrap();
    assert_eq!(*requests.borrow(), [AchievementsRequest::SignIn { username: "Player".into(), password: "secret".into() }]);
    assert_eq!(ui.component().get_ra_password(), "", "the password does not stay in the panel");
    // Signed in: who, and Sign out.
    ui.set_achievements(&AchievementsView {
        account: AchievementsAccount::SignedIn,
        user: "Signed in as Player · 1234 points".into(),
        game: "Xenogears: 1 of 2 achievements unlocked, 5 of 15 points.".into(),
        ..Default::default()
    });
    ui.update().unwrap();
    assert!(ElementHandle::find_by_accessible_label(ui.component(), "RetroAchievements user name").next().is_none());
    press(&ui, &element(&ui, "Sign out", AccessibleRole::Button));
    assert_eq!(requests.borrow().last(), Some(&AchievementsRequest::SignOut));
}

/// The system clipboard as a host gives it, in memory.
struct TestClipboard(Rc<RefCell<String>>);

impl xem_ui::Clipboard for TestClipboard {
    fn text(&self) -> Option<String> {
        Some(self.0.borrow().clone()).filter(|text| !text.is_empty())
    }
    fn set_text(&self, text: &str) {
        *self.0.borrow_mut() = text.into();
    }
}

/// `letter` with Control held, as the hosts give a shortcut.
fn shortcut(ui: &SettingsUi, letter: &str) {
    ui.dispatch(WindowEvent::KeyPressed { text: xem_ui::Key::Control.into() });
    ui.dispatch(WindowEvent::KeyPressed { text: letter.into() });
    ui.dispatch(WindowEvent::KeyReleased { text: letter.into() });
    ui.dispatch(WindowEvent::KeyReleased { text: xem_ui::Key::Control.into() });
}

/// `letter` as the hosts give a shortcut another program sent with no
/// Ctrl key down (Omarchy's Super+V has Hyprland send Ctrl+V): Control
/// pressed and released around the letter's press.
fn sent_shortcut(ui: &SettingsUi, letter: &str) {
    ui.dispatch(WindowEvent::KeyPressed { text: xem_ui::Key::Control.into() });
    ui.dispatch(WindowEvent::KeyPressed { text: letter.into() });
    ui.dispatch(WindowEvent::KeyReleased { text: xem_ui::Key::Control.into() });
    ui.dispatch(WindowEvent::KeyReleased { text: letter.into() });
}

#[test]
fn the_achievements_fields_paste_from_the_clipboard_and_the_password_never_leaves() {
    use xem_ui::AchievementsRequest;
    let gpu = pollster::block_on(Gpu::headless()).expect("a wgpu adapter");
    let settings = Rc::new(RefCell::new(SettingsService::with_defaults(MemoryStore::default())));
    let shared = SharedGpu { instance: gpu.instance.clone(), device: gpu.device.clone(), queue: gpu.queue.clone() };
    let mut ui = SettingsUi::new(shared, settings.clone(), (640, 900), 1.0).unwrap();
    let clipboard = Rc::new(RefCell::new(String::new()));
    xem_ui::set_clipboard(TestClipboard(clipboard.clone()));
    let requests = Rc::new(RefCell::new(Vec::new()));
    ui.set_achievements_offered(true);
    ui.on_achievements_request({ let requests = requests.clone(); move |request| requests.borrow_mut().push(request) });
    ui.update().unwrap();
    section(&mut ui, "Achievements", 7);

    // Ctrl+V pastes the clipboard into each field: typed, and sent as
    // Omarchy's Super+V sends it.
    let typed: fn(&SettingsUi, &str) = shortcut;
    let sent: fn(&SettingsUi, &str) = sent_shortcut;
    for (field, text, paste) in [("RetroAchievements user name", "Player", typed), ("RetroAchievements password", "pasted secret", sent)] {
        *clipboard.borrow_mut() = text.into();
        press(&ui, &element(&ui, field, AccessibleRole::TextInput));
        ui.update().unwrap();
        paste(&ui, "v");
    }
    assert_eq!(ui.component().get_ra_username(), "Player");
    assert_eq!(ui.component().get_ra_password(), "pasted secret");

    // Ctrl+A and Ctrl+C copy the user name, but nothing from the password.
    press(&ui, &element(&ui, "RetroAchievements user name", AccessibleRole::TextInput));
    shortcut(&ui, "a");
    shortcut(&ui, "c");
    assert_eq!(*clipboard.borrow(), "Player");
    press(&ui, &element(&ui, "RetroAchievements password", AccessibleRole::TextInput));
    shortcut(&ui, "a");
    shortcut(&ui, "c");
    shortcut(&ui, "x");
    assert_eq!(*clipboard.borrow(), "Player", "the password is never copied");
    assert_eq!(ui.component().get_ra_password(), "pasted secret", "nor cut");

    press(&ui, &element(&ui, "Sign in", AccessibleRole::Button));
    assert_eq!(*requests.borrow(), [AchievementsRequest::SignIn { username: "Player".into(), password: "pasted secret".into() }]);
}
