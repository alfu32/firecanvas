//! Windows and macOS windows. macOS asks the user for the screen recording
//! permission the first time.

use image::RgbaImage;
use xcap::Window as Native;

use super::Window;

fn find() -> Result<Vec<(Window, Native)>, String> {
    let own = std::process::id();
    let all = Native::all().map_err(|e| e.to_string())?;
    Ok(all
        .into_iter()
        .filter_map(|w| {
            let title = w.title().ok()?;
            if title.is_empty() || w.is_minimized().ok()? || w.pid().ok()? == own {
                return None;
            }
            let found = Window {
                id: w.id().ok()?,
                title,
                app: w.app_name().unwrap_or_default(),
                width: w.width().ok()?,
                height: w.height().ok()?,
            };
            (found.width >= 32 && found.height >= 32).then_some((found, w))
        })
        .collect())
}

pub fn windows() -> Result<Vec<Window>, String> {
    Ok(find()?.into_iter().map(|(w, _)| w).collect())
}

pub fn capture(id: u32) -> Result<RgbaImage, String> {
    let (_, window) = find()?.into_iter().find(|(w, _)| w.id == id).ok_or("that window is gone")?;
    let taken = window.capture_image().map_err(|e| format!("cannot picture the window: {e}"))?;
    // xcap may bring its own version of the image library
    RgbaImage::from_raw(taken.width(), taken.height(), taken.into_raw()).ok_or_else(|| "the picture is incomplete".into())
}
