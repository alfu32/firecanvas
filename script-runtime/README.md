# script-runtime — FireCanvas Bun script host (M6)

One sidecar process per open document; one Bun `Worker` per script class;
JSON-lines RPC over stdio. **The contract is `PROTOCOL.md`** — the Rust
backend (`src-tauri/`) implements against it; `src/protocol.ts` is the
TypeScript mirror and must be kept in sync (D-006..D-012 sync rule).

## Layout

```
src/protocol.ts     RPC message types + hook-result/UI normalization (D-010, D-014)
src/canvas.ts       canvas builders — RETURN DrawCmd nodes, match draw_list.rs
src/diff.ts         structural frame diff (repaint skip / dirty flags)
src/jsx-runtime.ts  JSX → UiNode {type, props, children} (D-011/D-014)
src/graph.ts        graph.line/bar/pie/scatter desugar (DESIGN §6)
src/bridge.ts       typed http/db/fs host-call stubs (Rust impl: M8/M9)
src/host.ts         sidecar entry: stdio loop, per-class workers, watchdog
src/worker.ts       worker entry: module load, hook dispatch, timers
templates/          component templates (blank/chart/table/kpi-card/data-panel/
                    hotspot-operator/nested-composition)
node_modules/firecanvas  in-repo shim: `import "firecanvas"` + JSX import source
```

## Commands

```sh
bun test          # 73 tests: protocol, canvas, diff, jsx, graph, e2e (real workers)
./build.sh        # sidecar → dist/ (binary + runtime sources, see PROTOCOL.md §8)
bun src/host.ts   # run the host in dev mode (JSON lines on stdin/stdout)
```

Deviation from D-012 note: Bun reads JSX config from tsconfig.json, not
bunfig.toml (Bun 1.4.5 has no jsx section in bunfig) — `tsconfig.json` is the
authoritative JSX config; the worker pre-transpiles user code so host
behavior is CWD/entry-point independent either way (PROTOCOL.md §5).

D-017 (2025-11-26, coordinator): `DrawCmd::Path` has `fill` (serde-default
`Option<Rgba>`) — `canvas.path({fill})` and `graph.pie` filled wedges use it;
wire shape is `"fill": [r,g,b,a] | null`, absent keys deserialize to `None`
for old frames. `stop_script` is terminate-on-empty (last instance removed →
worker terminated, re-placement re-boots from the source cache). Budget
default 1000 ms, `FC_BUDGET_MS` overrides.
