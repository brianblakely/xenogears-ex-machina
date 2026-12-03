//! The Android host. SDL3's Java layer (`SDLActivity`, subclassed by
//! `src/runtime/android`'s `XemActivity`) loads this library as `libmain.so` and
//! runs [`SDL_main`](app::SDL_main) on its SDL thread.
//!
//! - Startup: SDL window, wgpu surface on the activity's native window
//!   (Vulkan; the GLES backend only when Vulkan is unavailable), the shared
//!   `xem_host::View` (test scene and Slint settings panel on one device).
//! - Assets: a bundled APK asset read through SDL (the AssetManager); the
//!   user's discs imported through the Storage Access Framework ([`disc`]),
//!   the Japanese release's too, for its text, movies and voices (their
//!   package kept in the app's cache directory); settings in the app's
//!   internal files directory.
//! - Game: an imported Xenogears disc boots the game (`xem_host::Game`:
//!   60 frames a second, SPU audio through SDL3, pad 1 from the keyboard or
//!   a gamepad), its memory cards in the files directory.
//! - Lifecycle: SDL's application events drop the surface and stop the
//!   simulation clock ([`clock`]) and the game in the background and
//!   recreate the surface on return, with no catch-up.

pub mod clock;

#[cfg(target_os = "android")]
mod app;
#[cfg(target_os = "android")]
mod disc;
