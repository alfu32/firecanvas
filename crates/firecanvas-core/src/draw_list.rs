//! Display list produced by scripted objects.
//! The `canvas` JS API translates its method calls into these commands;
//! the GPUI renderer paints them translated by the instance anchor.

use serde::{Deserialize, Serialize};

use crate::Rgba;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DrawCmd {
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        color: Option<Rgba>,
        width: f32,
    },
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: Option<Rgba>,
        stroke: Option<Rgba>,
        stroke_width: f32,
        radius: f32,
    },
    Circle {
        cx: f32,
        cy: f32,
        r: f32,
        fill: Option<Rgba>,
        stroke: Option<Rgba>,
        stroke_width: f32,
    },
    Path {
        points: Vec<[f32; 2]>,
        color: Option<Rgba>,
        width: f32,
        close: bool,
        /// Fill color for closed paths (pie slices, area charts — D-017).
        /// `None` = stroke-only, the v1 behavior; serde default keeps
        /// old `.fcx` documents and RPC frames valid.
        #[serde(default)]
        fill: Option<Rgba>,
    },
    Text {
        x: f32,
        y: f32,
        content: String,
        size: f32,
        color: Option<Rgba>,
        weight: u16,
        family: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct DrawList(pub Vec<DrawCmd>);

impl DrawList {
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn push(&mut self, cmd: DrawCmd) {
        self.0.push(cmd);
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
