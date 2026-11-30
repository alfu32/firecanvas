//! Window pictures for the picker (D-048): the open windows, a picture of one,
//! and — where an application may not list windows (Wayland) — the system's own
//! screenshot dialog. These are window commands only: scripts, the command line
//! and MCP cannot look at the screen.

#[cfg(target_os = "linux")]
mod portal;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(any(windows, target_os = "macos"))]
mod native;

use std::io::Cursor;

use base64::{engine::general_purpose::STANDARD, Engine};
use image::{ImageFormat, RgbaImage};
use serde::Serialize;

/// Thumbnails are at most this large.
const THUMBNAIL: (u32, u32) = (320, 200);

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Window {
    pub id: u32,
    pub title: String,
    pub app: String,
    pub width: u32,
    pub height: u32,
}

/// What the picker can offer here.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Windows {
    /// Windows to choose from (not the application's own).
    pub windows: Vec<Window>,
    /// The system dialog can take the picture.
    pub system: bool,
    /// Why there is no list, or why it may be incomplete.
    pub note: String,
}

/// A picture ready for the canvas.
#[derive(Debug, Serialize)]
pub struct Picture {
    pub name: String,
    /// PNG.
    pub b64: String,
    pub width: u32,
    pub height: u32,
}

fn picture(name: &str, image: &RgbaImage) -> Result<Picture, String> {
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).map_err(|e| format!("cannot encode the picture: {e}"))?;
    Ok(Picture { name: name.to_string(), b64: STANDARD.encode(png.into_inner()), width: image.width(), height: image.height() })
}

/// Scale down to fit `limit`, keeping the shape; small pictures stay.
fn fit(image: RgbaImage, limit: (u32, u32)) -> RgbaImage {
    let scale = (f64::from(limit.0) / f64::from(image.width())).min(f64::from(limit.1) / f64::from(image.height()));
    if scale >= 1.0 {
        return image;
    }
    let size = |v: u32| ((f64::from(v) * scale).round() as u32).max(1);
    image::imageops::thumbnail(&image, size(image.width()), size(image.height()))
}

fn list() -> Windows {
    #[cfg(target_os = "linux")]
    {
        // under Wayland only X11 applications can be seen
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        match x11::windows() {
            Ok(windows) => Windows {
                note: if wayland {
                    "This is a Wayland session: only some windows can be listed. Use the system dialog for the others.".into()
                } else {
                    String::new()
                },
                windows,
                system: true,
            },
            Err(e) => Windows { windows: Vec::new(), system: true, note: format!("The windows cannot be listed ({e}).") },
        }
    }
    #[cfg(any(windows, target_os = "macos"))]
    {
        match native::windows() {
            Ok(windows) => Windows { windows, system: false, note: String::new() },
            Err(e) => Windows { windows: Vec::new(), system: false, note: format!("The windows cannot be listed ({e}).") },
        }
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        Windows { windows: Vec::new(), system: false, note: "Screenshots are not available on this system.".into() }
    }
}

fn shoot(id: u32) -> Result<RgbaImage, String> {
    #[cfg(target_os = "linux")]
    return x11::capture(id);
    #[cfg(any(windows, target_os = "macos"))]
    return native::capture(id);
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        let _ = id;
        Err("screenshots are not available on this system".into())
    }
}

#[tauri::command(async)]
pub fn capture_windows() -> Windows {
    list()
}

#[tauri::command(async)]
pub fn capture_thumbnail(id: u32) -> Result<Picture, String> {
    picture("", &fit(shoot(id)?, THUMBNAIL))
}

#[tauri::command(async)]
pub fn capture_window(id: u32) -> Result<Picture, String> {
    let name = list().windows.into_iter().find(|w| w.id == id).map(|w| w.title).ok_or("that window is gone")?;
    picture(&name, &shoot(id)?)
}

/// Let the system dialog take a picture (Linux).
#[tauri::command]
pub async fn capture_system() -> Result<Picture, String> {
    #[cfg(target_os = "linux")]
    {
        picture("Screenshot", &portal::capture().await?)
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("there is no system screenshot dialog here".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_keep_the_shape_and_pictures_are_png() {
        let small = fit(RgbaImage::new(1600, 400), THUMBNAIL);
        assert_eq!((small.width(), small.height()), (320, 80));
        assert_eq!(fit(RgbaImage::new(10, 10), THUMBNAIL).width(), 10);
        let made = picture("a", &RgbaImage::new(3, 2)).unwrap();
        assert!(made.b64.starts_with("iVBORw0KGgo") && (made.width, made.height) == (3, 2));
    }
}
