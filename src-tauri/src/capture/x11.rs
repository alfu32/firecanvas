//! The windows of an X11 display, as the window manager lists them.

use image::RgbaImage;
use x11rb::connection::Connection;
use x11rb::protocol::composite::{ConnectionExt as _, Redirect};
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, ImageFormat, ImageOrder, MapState, Window as Xid};
use x11rb::rust_connection::RustConnection;

use super::Window;

/// Larger than any screen: guards the memory a picture takes.
const MAX_SIDE: u16 = 16_384;

struct Display {
    connection: RustConnection,
    root: Xid,
}

fn fail(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Display {
    fn open() -> Result<Self, String> {
        let (connection, screen) = x11rb::connect(None).map_err(fail)?;
        let root = connection.setup().roots[screen].root;
        Ok(Self { connection, root })
    }

    fn atom(&self, name: &str) -> Result<Atom, String> {
        Ok(self.connection.intern_atom(false, name.as_bytes()).map_err(fail)?.reply().map_err(fail)?.atom)
    }

    fn property(&self, window: Xid, property: Atom) -> Result<(Vec<u8>, Vec<u32>), String> {
        let reply = self
            .connection
            .get_property(false, window, property, AtomEnum::ANY, 0, 4096)
            .map_err(fail)?
            .reply()
            .map_err(fail)?;
        let words = reply.value32().map(Iterator::collect).unwrap_or_default();
        Ok((reply.value, words))
    }

    fn text(&self, window: Xid, property: Atom) -> String {
        self.property(window, property).map_or_else(|_| String::new(), |(bytes, _)| String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The top level windows: the manager's list, else the root's children
    /// that carry a name.
    fn clients(&self) -> Result<Vec<Xid>, String> {
        let listed = self.property(self.root, self.atom("_NET_CLIENT_LIST")?)?.1;
        if !listed.is_empty() {
            return Ok(listed);
        }
        Ok(self.connection.query_tree(self.root).map_err(fail)?.reply().map_err(fail)?.children)
    }

    /// The root's child that holds `window`: itself, or the manager's frame.
    fn frame(&self, window: Xid) -> Result<Xid, String> {
        let mut current = window;
        for _ in 0..32 {
            let tree = self.connection.query_tree(current).map_err(fail)?.reply().map_err(fail)?;
            if tree.parent == self.root || tree.parent == x11rb::NONE {
                return Ok(current);
            }
            current = tree.parent;
        }
        Ok(current)
    }

    fn image(&self, drawable: u32, x: i16, y: i16, width: u16, height: u16) -> Result<RgbaImage, String> {
        let reply = self
            .connection
            .get_image(ImageFormat::Z_PIXMAP, drawable, x, y, width, height, !0)
            .map_err(fail)?
            .reply()
            .map_err(fail)?;
        let setup = self.connection.setup();
        let bits = setup.pixmap_formats.iter().find(|f| f.depth == reply.depth).map_or(0, |f| f.bits_per_pixel);
        let expected = usize::from(width) * usize::from(height) * 4;
        if bits != 32 || reply.data.len() < expected {
            return Err(format!("pictures of {} bit windows are not supported", reply.depth));
        }
        let little = setup.image_byte_order == ImageOrder::LSB_FIRST;
        let pixels = reply.data[..expected]
            .chunks_exact(4)
            .flat_map(|p| if little { [p[2], p[1], p[0], 255] } else { [p[1], p[2], p[3], 255] })
            .collect();
        RgbaImage::from_raw(width.into(), height.into(), pixels).ok_or_else(|| "the picture is incomplete".into())
    }

    /// The window's own contents, even where others cover it: the compositing
    /// extension keeps them.
    fn offscreen(&self, window: Xid) -> Result<RgbaImage, String> {
        let c = &self.connection;
        c.composite_query_version(0, 4).map_err(fail)?.reply().map_err(fail)?;
        let frame = self.frame(window)?;
        let size = c.get_geometry(window).map_err(fail)?.reply().map_err(fail)?;
        let at = c.translate_coordinates(window, frame, 0, 0).map_err(fail)?.reply().map_err(fail)?;
        // already redirected where a compositor runs; asking again is allowed
        c.composite_redirect_window(frame, Redirect::AUTOMATIC).map_err(fail)?.check().map_err(fail)?;
        let pixmap = c.generate_id().map_err(fail)?;
        let taken = c
            .composite_name_window_pixmap(frame, pixmap)
            .map_err(fail)?
            .check()
            .map_err(fail)
            .and_then(|()| self.image(pixmap, at.dst_x, at.dst_y, size.width, size.height));
        c.free_pixmap(pixmap).map_err(fail)?;
        c.composite_unredirect_window(frame, Redirect::AUTOMATIC).map_err(fail)?;
        c.flush().map_err(fail)?;
        taken
    }
}

pub fn windows() -> Result<Vec<Window>, String> {
    let display = Display::open()?;
    let (name, utf8_name, class, pid) = (
        Atom::from(AtomEnum::WM_NAME),
        display.atom("_NET_WM_NAME")?,
        Atom::from(AtomEnum::WM_CLASS),
        display.atom("_NET_WM_PID")?,
    );
    let own = std::process::id();
    let mut out = Vec::new();
    for id in display.clients()? {
        // a window may close while it is being looked at
        let Ok(attributes) = display.connection.get_window_attributes(id).map_err(fail).and_then(|c| c.reply().map_err(fail)) else {
            continue;
        };
        if attributes.map_state != MapState::VIEWABLE || display.property(id, pid).is_ok_and(|p| p.1.first() == Some(&own)) {
            continue;
        }
        let Ok(size) = display.connection.get_geometry(id).map_err(fail).and_then(|c| c.reply().map_err(fail)) else {
            continue;
        };
        let mut title = display.text(id, utf8_name);
        if title.is_empty() {
            title = display.text(id, name);
        }
        if title.is_empty() || size.width < 32 || size.height < 32 {
            continue;
        }
        // "instance\0Class\0"
        let app = display.text(id, class).split('\0').filter(|s| !s.is_empty()).next_back().unwrap_or("").to_string();
        out.push(Window { id, title, app, width: size.width.into(), height: size.height.into() });
    }
    Ok(out)
}

pub fn capture(id: u32) -> Result<RgbaImage, String> {
    let display = Display::open()?;
    let size = display.connection.get_geometry(id).map_err(fail)?.reply().map_err(|_| "that window is gone".to_string())?;
    if size.width > MAX_SIDE || size.height > MAX_SIDE {
        return Err("the window is too large".into());
    }
    display.offscreen(id).or_else(|_| {
        // without that: what the screen shows where the window is
        let at = display.connection.translate_coordinates(id, display.root, 0, 0).map_err(fail)?.reply().map_err(fail)?;
        let screen = display.connection.get_geometry(display.root).map_err(fail)?.reply().map_err(fail)?;
        let (x, y) = (at.dst_x.max(0), at.dst_y.max(0));
        let width = (i32::from(at.dst_x) + i32::from(size.width)).min(screen.width.into()) - i32::from(x);
        let height = (i32::from(at.dst_y) + i32::from(size.height)).min(screen.height.into()) - i32::from(y);
        if width <= 0 || height <= 0 {
            return Err("the window is off the screen".into());
        }
        display.image(display.root, x, y, width as u16, height as u16)
    })
}
