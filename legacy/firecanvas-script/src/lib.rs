//! FireCanvas scripting: QuickJS-embedded JS object classes.
//!
//! A script source is evaluated **once at class initialisation**. Its body may
//! define helpers/traits scoped to that class, and must expose hooks:
//! `onCreate(args...)` / `onUpdate(args...)` — either as top-level functions or
//! returned as properties of an object from the body's final expression.
//!
//! Every hook receives an `args` object containing `canvas` (drawing API whose
//! coordinates are relative to the object anchor) plus `width`, `height`,
//! `data` (instance payload) and `self` (entity metadata).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use firecanvas_core::{DrawCmd, DrawList, Rgba};
use rquickjs::{Context, Function, Object, Runtime};

#[derive(Debug, Clone)]
pub struct ScriptError(pub String);

impl std::fmt::Display for ScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ScriptError {}

impl From<rquickjs::Error> for ScriptError {
    fn from(e: rquickjs::Error) -> Self {
        ScriptError(e.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hook {
    Create,
    Update,
}

pub struct HookArgs {
    pub width: f64,
    pub height: f64,
    pub data: serde_json::Value,
    pub init_args: serde_json::Value,
    pub entity_meta: serde_json::Value,
}

const INTERRUPT_BUDGET: Duration = Duration::from_millis(250);

/// One engine per document. Class scripts persist as globals between calls.
pub struct ScriptEngine {
    rt: Runtime,
    ctx: Context,
}

struct CanvasBuffer {
    list: RefCell<DrawList>,
}

impl ScriptEngine {
    pub fn new() -> Result<Self, ScriptError> {
        let rt = Runtime::new().map_err(err)?;
        rt.set_memory_limit(64 * 1024 * 1024);
        rt.set_max_stack_size(1024 * 1024);
        let ctx = Context::full(&rt).map_err(err)?;

        let engine_result = Self { rt, ctx };
        Ok(engine_result)
    }

    /// Evaluate a class script body. Runs once per class.
    pub fn eval_class(&self, source: &str) -> Result<(), ScriptError> {
        // refresh the interrupt deadline so this evaluation gets its full budget
        // (the handler thread-local is shared and run_hook-only refreshes would
        // leave stale, already-expired deadlines here)
        // rquickjs interrupt handler semantics: return TRUE to interrupt.
        DEADLINE.with(|d| *d.borrow_mut() = Instant::now() + INTERRUPT_BUDGET);
        self.rt.set_interrupt_handler(Some(Box::new(move || {
            // conservative wall-clock guard refreshed per call site; handlers
            // cannot see engine state, so use a coarse deadline via thread-local
            DEADLINE.with(|d| Instant::now() >= *d.borrow())
        })));

        self.ctx.with(|ctx| {
            // clear previous hook globals
            let globals = ctx.globals();
            for name in ["__fc_onCreate", "__fc_onUpdate", "__fc_class"] {
                let _: Result<(), _> = globals.remove(name);
            }

            // The user body runs inside an IIFE so `let/const` don't leak into
            // other classes; anything returned that names hooks is promoted.
            let mut wrapped = String::from("(function() { {\n");
            wrapped.push_str(source);
            wrapped.push_str(
                "\n; return (typeof onCreate !== 'undefined' || typeof onUpdate !== 'undefined') ? \
                 ({ onCreate: (typeof onCreate !== 'undefined' ? onCreate : undefined), \
                 onUpdate: (typeof onUpdate !== 'undefined' ? onUpdate : undefined) }) : null; } })",
            );

            let factory: Function = ctx
                .eval::<Function, _>(wrapped.as_str())
                .map_err(|e| js_err_from_ctx(&ctx, e))?;
            let class_obj: Option<Object> = factory
                .call(())
                .map_err(|e| js_err_from_ctx(&ctx, e))?;

            if let Some(obj) = class_obj {
                let globals = ctx.globals();
                if let Some(f) = obj.get::<_, Option<Function>>("onCreate")? {
                    globals.set("__fc_onCreate", f)?;
                }
                if let Some(f) = obj.get::<_, Option<Function>>("onUpdate")? {
                    globals.set("__fc_onUpdate", f)?;
                }
            }
            Ok(())
        })
    }

    pub fn has_hook(&self, hook: Hook) -> bool {
        self.ctx.with(|ctx| {
            let name = match hook {
                Hook::Create => "__fc_onCreate",
                Hook::Update => "__fc_onUpdate",
            };
            ctx.globals()
                .get::<_, rquickjs::Value>(name)
                .map(|v| v.is_function())
                .unwrap_or(false)
        })
    }

    /// Run a hook and return the display list the script drew.
    pub fn run_hook(&self, hook: Hook, args: &HookArgs) -> Result<DrawList, ScriptError> {
        DEADLINE.with(|d| *d.borrow_mut() = Instant::now() + INTERRUPT_BUDGET);

        let buffer = Rc::new(CanvasBuffer {
            list: RefCell::new(DrawList::default()),
        });

        let result: Result<(), ScriptError> = self.ctx.with(|ctx| {
            let name = match hook {
                Hook::Create => "__fc_onCreate",
                Hook::Update => "__fc_onUpdate",
            };
            let func: Function = ctx
                .globals()
                .get(name)
                .map_err(|e| js_err_from_ctx(&ctx, e))?;

            // build args: { canvas, width, height, data, init: args, self: meta }
            let arg_obj = Object::new(ctx.clone())?;
            arg_obj.set("canvas", canvas_object(ctx.clone(), &buffer)?)?;
            arg_obj.set("width", args.width)?;
            arg_obj.set("height", args.height)?;
            arg_obj.set(
                "data",
                json_into_js(ctx.clone(), &args.data)?,
            )?;
            arg_obj.set("init", json_into_js(ctx.clone(), &args.init_args)?)?;
            arg_obj.set("self", json_into_js(ctx.clone(), &args.entity_meta)?)?;

            let undefined = rquickjs::Undefined;
            func.call::<_, ()>((arg_obj, undefined))
                .map_err(|e| js_err_from_ctx(&ctx, e))?;
            Ok(())
        });

        let list = buffer.list.borrow().clone();
        let _ = result?; // surface JS errors after taking the visible frame
        Ok(list)
    }
}

thread_local! {
    static DEADLINE: std::cell::RefCell<Instant> = std::cell::RefCell::new(Instant::now());
}

fn err(e: impl std::fmt::Display) -> ScriptError {
    ScriptError(e.to_string())
}

fn js_err(v: impl std::fmt::Debug) -> ScriptError {
    ScriptError(format!("{v:?}").replace('\n', " ").chars().take(400).collect())
}

/// Best-effort extraction of a JS exception's message + stack from the
/// context's pending-exception slot.
fn js_err_from_ctx(ctx: &rquickjs::Ctx<'_>, e: rquickjs::Error) -> ScriptError {
    use rquickjs::CaughtError;
    let caught = CaughtError::from_error(ctx, e);
    let mut msg = caught.to_string();
    if let CaughtError::Exception(ex) = &caught {
        if let Some(stack) = ex.stack() {
            let short: Vec<&str> = stack.lines().take(3).collect();
            msg.push_str(" \u{2014} ");
            msg.push_str(&short.join(" | "));
        }
    }
    ScriptError(msg.replace('\n', " ").chars().take(600).collect())
}

/// Build the `canvas` JS object. Coordinates are relative to the entity anchor;
/// each hook call starts with a fresh, empty draw list.
fn canvas_object<'js>(
    ctx: rquickjs::Ctx<'js>,
    buffer: &Rc<CanvasBuffer>,
) -> Result<Object<'js>, ScriptError> {
    let obj = Object::new(ctx.clone()).map_err(js_err)?;

    let buf = buffer.clone();
    obj.set(
        "line",
        Func::new(move |x1: f64, y1: f64, x2: f64, y2: f64, opts: rquickjs::function::Opt<rquickjs::Value>| {
            push_cmd(&buf, || DrawCmd::Line {
                x1: x1 as f32,
                y1: y1 as f32,
                x2: x2 as f32,
                y2: y2 as f32,
                color: opt_color(opts.0.as_ref(), "color"),
                width: opt_num(opts.0.as_ref(), "width").unwrap_or(2.0) as f32,
            });
        }),
    )
    .map_err(js_err)?;

    let buf = buffer.clone();
    obj.set(
        "rect",
        Func::new(move |x: f64, y: f64, w: f64, h: f64, opts: rquickjs::function::Opt<rquickjs::Value>| {
            push_cmd(&buf, || DrawCmd::Rect {
                x: x as f32,
                y: y as f32,
                w: w as f32,
                h: h as f32,
                fill: opt_color(opts.0.as_ref(), "fill"),
                stroke: opt_color(opts.0.as_ref(), "stroke"),
                stroke_width: opt_num(opts.0.as_ref(), "strokeWidth").unwrap_or(0.0) as f32,
                radius: opt_num(opts.0.as_ref(), "radius").unwrap_or(0.0) as f32,
            });
        }),
    )
    .map_err(js_err)?;

    let buf = buffer.clone();
    obj.set(
        "circle",
        Func::new(move |cx: f64, cy: f64, r: f64, opts: rquickjs::function::Opt<rquickjs::Value>| {
            push_cmd(&buf, || DrawCmd::Circle {
                cx: cx as f32,
                cy: cy as f32,
                r: r as f32,
                fill: opt_color(opts.0.as_ref(), "fill"),
                stroke: opt_color(opts.0.as_ref(), "stroke"),
                stroke_width: opt_num(opts.0.as_ref(), "strokeWidth").unwrap_or(0.0) as f32,
            });
        }),
    )
    .map_err(js_err)?;

    let buf = buffer.clone();
    obj.set(
        "path",
        Func::new(move |pts: rquickjs::function::Rest<rquickjs::Value>, opts: rquickjs::function::Opt<rquickjs::Value>| {
            let points = js_points(&pts.0);
            push_cmd(&buf, || DrawCmd::Path {
                points,
                color: opt_color(opts.0.as_ref(), "color"),
                width: opt_num(opts.0.as_ref(), "width").unwrap_or(2.0) as f32,
                close: opt_bool(opts.0.as_ref(), "close").unwrap_or(false),
            });
        }),
    )
    .map_err(js_err)?;

    let buf = buffer.clone();
    obj.set(
        "text",
        Func::new(
            move |x: f64, y: f64, content: String, opts: rquickjs::function::Opt<rquickjs::Value>| {
                push_cmd(&buf, || DrawCmd::Text {
                    x: x as f32,
                    y: y as f32,
                    content,
                    size: opt_num(opts.0.as_ref(), "size").unwrap_or(14.0) as f32,
                    color: opt_color(opts.0.as_ref(), "color"),
                    weight: opt_num(opts.0.as_ref(), "weight").unwrap_or(400.0) as u16,
                    family: opt_str(opts.0.as_ref(), "family").unwrap_or_default(),
                });
            },
        ),
    )
    .map_err(js_err)?;

    let buf = buffer.clone();
    obj.set(
        "clear",
        Func::new(move || buf.list.borrow_mut().clear()),
    )
    .map_err(js_err)?;

    Ok(obj)
}

use rquickjs::function::Func;

fn push_cmd(buf: &Rc<CanvasBuffer>, make: impl FnOnce() -> DrawCmd) {
    buf.list.borrow_mut().push(make());
}

/// Accepts `#rrggbb`, `#rrggbbaa`, `rrggbb`, `rrggbbaa`, `[r,g,b(,a)]`,
/// Parse a JS color value: `#rrggbb`, `#rrggbbaa`, `[r,g,b(,a)]` or
/// `{r,g,b,a}`. `null`/`undefined` or unparseable → None.
fn parse_color(v: &rquickjs::Value<'_>) -> Option<Rgba> {
    use rquickjs::Coerced;
    if v.is_undefined() || v.is_null() {
        return None;
    }
    if v.is_array() {
        if let Some(arr) = v.clone().into_array() {
            let mut rgba = [0u8, 0u8, 0u8, 255u8];
            for (i, slot) in arr.iter::<Coerced<f64>>().take(4).enumerate() {
                let Ok(c) = slot else { return None };
                rgba[i] = (c.0.clamp(0.0, 255.0)) as u8;
            }
            return Some(rgba);
        }
        return None;
    }
    if v.is_string() {
        let s = v.clone().get::<Coerced<String>>().ok()?;
        let raw = s.0.trim().trim_start_matches('#');
        let hex = |range: std::ops::Range<usize>| -> Option<u8> {
            u8::from_str_radix(raw.get(range)?, 16).ok()
        };
        return match raw.len() {
            6 => Some([hex(0..2)?, hex(2..4)?, hex(4..6)?, 255]),
            8 => Some([hex(0..2)?, hex(2..4)?, hex(4..6)?, hex(6..8)?]),
            _ => None,
        };
    }
    if let Some(o) = v.clone().into_object() {
        let num = |k: &str| -> Option<u8> {
            o.get::<_, rquickjs::Value>(k)
                .ok()
                .filter(|v| !v.is_undefined())
                .and_then(|v| v.get::<Coerced<f64>>().ok())
                .map(|n| n.0 as u8)
        };
        let r = num("r")?;
        let g = num("g")?;
        let b = num("b")?;
        let a = num("a").unwrap_or(255);
        return Some([r, g, b, a]);
    }
    None
}

/// Look up a color-valued option key (returns None for absent keys too).
fn opt_color(opts: Option<&rquickjs::Value<'_>>, key: &str) -> Option<Rgba> {
    let v = opt_value(opts, key)?;
    parse_color(&v)
}

/// Get an option key, treating absent properties and `undefined` uniformly as None
/// (rquickjs 0.9 `get` returns Ok(undefined) for missing keys).
fn opt_value<'js>(opts: Option<&rquickjs::Value<'js>>, key: &str) -> Option<rquickjs::Value<'js>> {
    let obj = opts?.as_object()?;
    let v = obj.get::<_, rquickjs::Value>(key).ok()?;
    if v.is_undefined() {
        None
    } else {
        Some(v)
    }
}

fn opt_num(opts: Option<&rquickjs::Value<'_>>, key: &str) -> Option<f64> {
    use rquickjs::Coerced;
    let v = opt_value(opts, key)?;
    v.get::<Coerced<f64>>().ok().map(|n| n.0)
}

fn opt_bool(opts: Option<&rquickjs::Value<'_>>, key: &str) -> Option<bool> {
    let v = opt_value(opts, key)?;
    v.get::<bool>().ok()
}

fn opt_str(opts: Option<&rquickjs::Value<'_>>, key: &str) -> Option<String> {
    let v = opt_value(opts, key)?;
    use rquickjs::Coerced;
    v.get::<Coerced<String>>().ok().map(|s| s.0)
}

// ---------------------------------------------------------------------------
// serde_json ↔ JS value conversion
// ---------------------------------------------------------------------------

fn json_into_js<'js>(
    ctx: rquickjs::Ctx<'js>,
    value: &serde_json::Value,
) -> Result<rquickjs::Value<'js>, ScriptError> {
    use serde_json::Value as J;
    Ok(match value {
        J::Null => rquickjs::Value::new_undefined(ctx),
        J::Bool(b) => rquickjs::Value::new_bool(ctx, *b),
        J::Number(n) => {
            if let Some(f) = n.as_f64() {
                rquickjs::Value::new_number(ctx, f)
            } else {
                rquickjs::Value::new_undefined(ctx)
            }
        }
        J::String(s) => rquickjs::String::from_str(ctx, s)
            .map_err(err)?
            .into_value(),
        J::Array(items) => {
            let arr = rquickjs::Array::new(ctx.clone()).map_err(err)?;
            for (i, item) in items.iter().enumerate() {
                arr.set(i, json_into_js(ctx.clone(), item)?).map_err(err)?;
            }
            arr.into_value()
        }
        J::Object(map) => {
            let o = Object::new(ctx.clone()).map_err(err)?;
            for (k, v) in map {
                o.set(k.as_str(), json_into_js(ctx.clone(), v)?)
                    .map_err(err)?;
            }
            o.into_value()
        }
    })
}

/// Flatten JS arguments into point pairs: accepts a single `[[x,y],...]` array
/// argument, or a flat list of pair arguments (`canvas.path([a,b], [c,d], ...)`).
fn js_points(values: &[rquickjs::Value]) -> Vec<[f32; 2]> {
    use rquickjs::Coerced;
    let extract = |v: &rquickjs::Value| -> Option<[f32; 2]> {
        let arr = v.clone().into_array()?;
        let mut it = arr.iter::<Coerced<f64>>();
        Some([it.next()?.ok()?.0 as f32, it.next()?.ok()?.0 as f32])
    };

    // Single argument containing an array of pairs (or a flat 2N-list)
    if values.len() == 1 {
        if let Some(top) = values[0].clone().into_array() {
            let vals: Vec<rquickjs::Value> = top.iter::<rquickjs::Value>().filter_map(|v| v.ok()).collect();
            // Flat list [x1, y1, x2, y2, ...]
            if vals.iter().all(|v| v.is_number()) && vals.len() % 2 == 0 {
                return vals
                    .chunks(2)
                    .map(|c| {
                        [
                            c[0].get::<Coerced<f64>>().map(|n| n.0).unwrap_or(0.0) as f32,
                            c[1].get::<Coerced<f64>>().map(|n| n.0).unwrap_or(0.0) as f32,
                        ]
                    })
                    .collect();
            }
            // List of pairs [[x,y], ...]
            return vals.iter().filter_map(extract).collect();
        }
    }
    values.iter().filter_map(extract).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_engine_same_clock_source() {
        let src = r##"
            function fmt(d) {
                const p = (n) => (n < 10 ? '0' + n : '' + n);
                return p(d.getHours()) + ':' + p(d.getMinutes()) + ':' + p(d.getSeconds());
            }
            function onCreate(args) {
                args.canvas.rect(0, 0, args.width, args.height, { fill: '#101018cc', radius: 10 });
                args.canvas.text(10, 28, fmt(new Date()), { size: 20, color: '#9fc7ffff', family: 'monospace' });
            }
            function onUpdate(args) {
                args.canvas.clear();
                args.canvas.rect(0, 0, args.width, args.height, { fill: '#101018cc', radius: 10 });
                args.canvas.text(10, 28, fmt(new Date()), { size: 20, color: '#9fc7ffff', family: 'monospace' });
            }
        "##;
        let args = |id| HookArgs {
            width: 170.0,
            height: 44.0,
            data: serde_json::Value::Null,
            init_args: serde_json::Value::Null,
            entity_meta: serde_json::json!({"id": id}),
        };
        for k in 0..3usize {
            let engine = ScriptEngine::new().unwrap();
            engine.eval_class(src).unwrap();
            let r = engine.run_hook(Hook::Create, &args(k));
            eprintln!("engine {k} create: {r:?}");
            let r2 = engine.run_hook(Hook::Update, &args(k));
            eprintln!("engine {k} update: {r2:?}");
            assert!(r.is_ok(), "engine {k} onCreate failed: {:?}", r.err());
            assert!(r2.is_ok(), "engine {k} onUpdate failed: {:?}", r2.err());
        }
    }

    #[test]
    fn infinite_loop_times_out() {
        let engine = ScriptEngine::new().unwrap();
        engine
            .eval_class("function onCreate(args) { while(true) {} }")
            .unwrap();
        let args = HookArgs {
            width: 1.0,
            height: 1.0,
            data: serde_json::Value::Null,
            init_args: serde_json::Value::Null,
            entity_meta: serde_json::Value::Null,
        };
        assert!(engine.run_hook(Hook::Create, &args).is_err());
    }

    #[test]
    fn script_exception_returns_error() {
        let engine = ScriptEngine::new().unwrap();
        engine
            .eval_class("function onCreate(args) { throw new Error('boom'); }")
            .unwrap();
        let args = HookArgs {
            width: 10.0,
            height: 10.0,
            data: serde_json::Value::Null,
            init_args: serde_json::Value::Null,
            entity_meta: serde_json::Value::Null,
        };
        let e = engine.run_hook(Hook::Create, &args).unwrap_err();
        assert!(e.to_string().contains("boom"));
    }

    #[test]
    fn clock_example_updates() {
        // A scripted clock class: QuickJS provides the Date builtin.
        let engine = ScriptEngine::new().unwrap();
        let source = r##"
            function fmt(args) {
                const d = new Date();
                const p = (n) => (n < 10 ? '0' + n : '' + n);
                return p(d.getHours()) + ':' + p(d.getMinutes()) + ':' + p(d.getSeconds());
            }
            function onUpdate(args) {
                args.canvas.clear();
                args.canvas.text(4, 22, fmt(args), { size: 18, color: '#1a6de0ff' });
            }
        "##;
        engine.eval_class(source).unwrap();
        assert!(engine.has_hook(Hook::Update));
        let args = HookArgs {
            width: 160.0,
            height: 40.0,
            data: serde_json::Value::Null,
            init_args: serde_json::Value::Null,
            entity_meta: serde_json::json!({"id": 1}),
        };
        let first = engine.run_hook(Hook::Update, &args).unwrap();
        // Sleep just over one second so the wall-clock seconds advance.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let second = engine.run_hook(Hook::Update, &args).unwrap();
        let text = |dl: &DrawList| match &dl.0[0] {
            DrawCmd::Text { content, size, color, .. } => (content.clone(), *size, *color),
            other => panic!("expected text, got {other:?}"),
        };
        let (t1, s1, c1) = text(&first);
        let (t2, s2, c2) = text(&second);
        assert_eq!(s1, 18.0);
        assert_eq!(c1, Some([0x1a, 0x6d, 0xe0, 0xff]));
        assert_ne!(t1, t2, "clock text should advance: {t1} vs {t2}");
        assert!(t2.split(':').count() == 3, "format h:m:s, got {t2}");
    }

    #[test]
    fn prototype_traits_shared() {
        let engine = ScriptEngine::new().unwrap();
        let source = r##"
            let PROTOTYPE = {};
            PROTOTYPE.WIDTH = 200;
            function onUpdate(args) {
                args.canvas.rect(0, 0, PROTOTYPE.WIDTH, args.height, {fill: "#00ff00"});
            }
        "##;
        engine.eval_class(source).unwrap();
        let args = HookArgs {
            width: 20.0,
            height: 30.0,
            data: serde_json::Value::Null,
            init_args: serde_json::Value::Null,
            entity_meta: serde_json::Value::Null,
        };
        let list = engine.run_hook(Hook::Update, &args).unwrap();
        match &list.0[0] {
            DrawCmd::Rect { w, fill, .. } => {
                assert_eq!(*w, 200.0);
                assert_eq!(*fill, Some([0, 255, 0, 255]));
            }
            other => panic!("expected rect, got {other:?}"),
        }
    }

    #[test]
    fn canvas_api_basic_draw() {
        let engine = ScriptEngine::new().unwrap();
        let source = r##"
            let baseColor = {r: 200, g: 40, b: 40};
            function onCreate(args) {
                args.canvas.rect(10, 10, 100, 50, {fill: baseColor, stroke: "#202020ff", strokeWidth: 2, radius: 4});
                args.canvas.text(12, 30, "hello", {size: 14, color: "#fff"});
                args.canvas.circle(50, 50, 20, {fill: [0, 0, 255, 128]});
                args.canvas.line(0, 0, 100, 50, {color: "#000", width: 1});
                args.canvas.path([[0,0],[10,10],[20,0]], {close: true});
            }
            function onUpdate(args) {
                args.canvas.clear();
                args.canvas.text(0, 0, "count=" + args.data.count, {size: 12});
            }
        "##;
        engine.eval_class(source).unwrap();
        assert!(engine.has_hook(Hook::Create));
        assert!(engine.has_hook(Hook::Update));

        let args = HookArgs {
            width: 100.0,
            height: 50.0,
            data: serde_json::json!({"count": 0}),
            init_args: serde_json::Value::Null,
            entity_meta: serde_json::json!({"id": 1}),
        };
        let list = engine.run_hook(Hook::Create, &args).unwrap();
        assert_eq!(list.0.len(), 5);
        match &list.0[0] {
            DrawCmd::Rect { fill, stroke, radius, .. } => {
                assert_eq!(*fill, Some([200, 40, 40, 255]));
                assert_eq!(*stroke, Some([0x20, 0x20, 0x20, 0xff]));
                assert_eq!(*radius, 4.0);
            }
            other => panic!("expected rect, got {other:?}"),
        }
        match &list.0[2] {
            DrawCmd::Circle { fill: Some(f), .. } => assert_eq!(*f, [0, 0, 255, 128]),
            other => panic!("expected circle, got {other:?}"),
        }

        let args = HookArgs {
            width: 100.0,
            height: 50.0,
            data: serde_json::json!({"count": 7}),
            init_args: serde_json::Value::Null,
            entity_meta: serde_json::json!({"id": 1}),
        };
        let list = engine.run_hook(Hook::Update, &args).unwrap();
        assert_eq!(list.0.len(), 1);
        match &list.0[0] {
            DrawCmd::Text { content, .. } => assert_eq!(content, "count=7"),
            other => panic!("expected text, got {other:?}"),
        }
    }
}
