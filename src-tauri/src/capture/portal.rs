//! The desktop's screenshot dialog (xdg-desktop-portal): the only way to
//! picture other windows under Wayland.

use ashpd::desktop::screenshot::Screenshot;
use image::RgbaImage;

pub async fn capture() -> Result<RgbaImage, String> {
    let fail = |e: ashpd::Error| format!("the system dialog gave no picture: {e}");
    let response = Screenshot::request().interactive(true).modal(true).send().await.map_err(fail)?.response().map_err(fail)?;
    let path = url::Url::parse(response.uri().as_str())
        .ok()
        .and_then(|u| u.to_file_path().ok())
        .ok_or("the system dialog did not return a file")?;
    let picture = image::open(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok(picture.to_rgba8())
}
