# Canonical store description

Single source for the Snap Store, Microsoft Store, AppStream metainfo and
the GitHub release page. Keep store-specific limits in mind (Snap summary
≤ 110 chars; MS Store description ≤ 10 000 chars).

## Name

FireCanvas

## Summary (≤ 110 chars, Snap + MS Store short description)

Infinite sketching canvas with programmable, data-connected objects.

## Keywords

canvas, sketch, diagram, dashboard, scripting, typescript, data, database,
components, powerbi, whiteboard, prototypes

## Category

- Snap Store: `Graphics` (secondary `Utility`)
- MS Store: `Productivity > Graphics & Design` / `Developer tools`
- AppStream: `Graphics`, `Development`, `Office`

## Long description

FireCanvas is an infinite sketching canvas where every object can be a live,
scripted, data-connected component — bring your own drawings, dashboards and
annotated data views to life.

Draw freely with ink, shapes, text and tables; drop in images and
screenshots; then go further: any object can carry a TypeScript or
JavaScript script running in an embedded Bun runtime. Scripts draw through a
returnable drawable API (the host diffs content changes), render their own
panels in JSX using the app's real component library — including the Monaco
code editor — and can query the document model and apply changes to other
objects, guarded against runaway feedback loops.

Object prototypes let you define reusable component types: declared
properties (per-instance or shared with every instance), draggable hotspots,
a dedicated three-panel prototype editor (code, preview, drawing canvas) and
a prototype browser. Creating a component from a template fills in every
hook with commented, runnable stubs.

Everything lives in an open `.fcx` document, and exports to PNG, JPEG, GIF,
PDF or a self-contained interactive HTML page. Database connectors
(PostgreSQL, MySQL/MariaDB, SQLite, MSSQL, H2, Oracle) roll out as the
script API's data layer.

- Infinite canvas with press-drag-release creation, marquee selection,
  middle-drag panning
- TypeScript/JavaScript components (embedded Bun runtime, no install needed)
- JSX component panels with live app components and Monaco
- Object prototypes: properties, hotspots, template gallery
- Model access with cascade guards
- Export: PNG, JPEG, GIF, PDF, HTML

## Privacy / permissions wording

FireCanvas runs fully offline by default; network access is used only by
explicit script APIs (HTTP, database connections) that you configure.
Documents are stored locally.

## Screenshot captions

1. firecanvas-main-canvas.png — "Scripted components on the infinite canvas,
   with the live component-UI panel in the inspector."
