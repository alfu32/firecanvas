<p align="center"><img src="src-tauri/icons/128x128@2x.png" width="128" alt="FireCanvas icon"></p>

<h1 align="center">FireCanvas</h1>

<p align="center"><strong>An infinite canvas for sketches, diagrams and live, scripted objects.</strong></p>

<p align="center">
  <a href="https://github.com/alfu32/firecanvas/releases/latest">Download</a> ·
  <a href="https://snapcraft.io/firecanvas">Snap Store</a> ·
  <a href="PRIVACY.md">Privacy</a> ·
  <a href="https://github.com/alfu32/firecanvas/issues">Support</a>
</p>

![The FireCanvas Home screen](docs/screenshots/home.png)

FireCanvas is an infinite canvas where drawings come alive. Sketch with shapes,
ink, curves and text, then drop in objects that calculate, update and talk to
each other: charts, planners, tables, data sources, stream operators, an email
box and an AI agent.

## Start from a sample

The Home screen opens ready-made documents for the household and the office.
Select an object and change its entries, one per line.

| Household | Office |
|---|---|
| Healthy family menu as a table, and a shopping list (AI) | Team board: to do, in progress, done |
| Fuel prices near you: table and chart with median | |
| Weekend ideas near you (AI) | Project timeline by week |
| Monthly budget with a chart | Meeting agenda with start times |
| Chore rota that rotates weekly | Invoice with tax and total |
| Bills and due dates | |
| Meal plan and shopping list | |

The AI samples need your own AI account (*Data ▸ AI accounts*), and a place
picked on the map. The menu and weekend ideas refresh every seven days while the
document is open, or when you press **Run now**; save the document to keep the
answers. Web search needs a Claude account and costs extra. AI answers can be
wrong: check shops, prices and events, and treat the menu as general guidance,
not medical advice.

| | |
|---|---|
| ![Monthly budget](docs/screenshots/budget.png) | ![Team board](docs/screenshots/team-board.png) |
| ![Project timeline](docs/screenshots/timeline.png) | ![Invoice](docs/screenshots/invoice.png) |

## Draw

- Rectangles, ellipses, lines, freehand ink, Bézier paths with a pen tool, and
  text you edit on the canvas.
- Select by window: left to right takes what is fully inside, right to left also
  what it touches. Move, resize, rotate, duplicate, reorder, undo and redo.
- Ready shapes, arrows and diagram symbols with drag handles.

![Diagram shapes with drag handles and properties](packaging/store/msstore/screenshots/4-diagram.png)

## Screenshots of windows

**Screenshot** (Home ▸ Draw) lists your open windows with previews; the one you
pick is placed on the canvas and saved with the document. On Wayland (the usual
Linux session today) applications may not look at other windows, so use **the
system dialog** in the picker. macOS asks for the screen recording permission the
first time.

## Make things live

- Link an object's **outputs** to another's **inputs**: a slider drives a gauge,
  a data source feeds a chart.
- Dashboard objects: figures, bar, line and pie charts, gauges, clocks.
- **Snapshot** objects capture a moment and keep it in the file; live objects
  keep updating.

![A dashboard of linked objects](packaging/store/msstore/screenshots/3-dashboard.png)

## Streams

Operators modelled on ReactiveX, under the **Streams** tab: interval, switches,
map, filter, scan, take, skip, distinct until changed, pairwise, buffer, delay,
debounce, throttle, duplicate, log, merge, zip and combine latest. Every value
arrives, in order. Boxes have at most four ports.

![A stream pipeline](packaging/store/msstore/screenshots/2-streams.png)

## Work with tables

Under the **Tables** tab:

| Box | What it does |
|---|---|
| Table file | Reads a CSV, TSV, Excel (`.xlsx`, `.xls`), OpenDocument (`.ods`) or HTML file, in a folder you allow. Records linked into it are added to a CSV or TSV file, or update rows by a primary key |
| JSON to table | Picks columns out of JSON by clicking in a tree of what arrives; gives rows and CSV text |
| Table from content | Turns pasted or linked CSV, HTML or spreadsheet data into a table |
| CSV to JSON | Turns CSV text into objects, rows as lists and headers (Table file gives these too) |
| Table | Shows rows; choose columns and the first row shown |
| Select columns | Keeps, orders and renames columns: `*`, `name`, `name as Title`, `-name` |
| Filter rows | One condition per line, such as `price > 30` or `name contains an`; all or any |
| Join tables | Inner, left, right, full, semi and anti joins on the columns you name |

![Two tables filtered, joined and shown](docs/screenshots/tables.png)

![Records written into a CSV file by primary key](docs/screenshots/table-upsert.png)

![Choosing columns from a tree of JSON](docs/screenshots/json-mapper.png)

**JSON composer** places up to eight inputs into one structure, and **JSON
wrapper** puts one input into a JSON template. Both show a preview.

![Placing several inputs into one JSON structure](docs/screenshots/json-composer.png)

Tables read up to 10,000 rows and 256 columns from files up to 10 MB.

## Pick places on a map

The **Location** object (Insert ▸ Inputs) holds a place you choose on a map, by
searching or clicking, and passes it to the objects you link.

![Picking a location on the map](docs/screenshots/location.png)

## Connect to your data

| Source | What it does | You provide |
|---|---|---|
| Web | Reads a web address (JSON, XML or text) | The address |
| File | Reads a text file | A folder you allow |
| Fuel prices | Stations near a place with their prices, from Google Maps | Your own Google Places API key (*Data ▸ API keys*). Requests may be billed to you; price data does not exist everywhere; no history is kept |
| Database | Runs a query on SQLite, PostgreSQL, MySQL/MariaDB, SQL Server or H2 | A connection under *Data access* |
| Email | Reads one mail folder with filters and emits the messages as a set; changes nothing | A mail account: Gmail or Microsoft (signed in, see below), or IMAP with a password or app password |
| Send email | Sends linked text, with a calendar file if events are linked, when you press **Send now** or on each change if you choose | The same mail accounts; IMAP accounts send through SMTP |
| AI agent | Sends inputs to a language model with your task, on each new input or on a schedule, optionally with web search, and keeps the last answer | Your own API key (Anthropic, OpenAI or a compatible server). Requests may be billed to you |

A document asks your permission before it reaches any of these.

## Set up the AI agent

1. **Add an account** under **Objects ▸ AI accounts**: a name, the provider
   (Anthropic, OpenAI or an OpenAI-compatible server) and your developer API key.
   A chat subscription login does not work. For your own server also enter its
   address, such as `http://localhost:11434/v1`.
2. **Place the box:** type *AI agent* in *Search tools*, click it, then click the
   canvas.
3. **Select it and fill in Properties:**

   | Property | Meaning |
   |---|---|
   | Task | What to do with each input |
   | AI account | The account's name; may be empty if there is only one |
   | Model | May be empty for Claude; required for other providers |
   | Ask again every (days) | `0`: for each new input; `7`: weekly, while the document is open |
   | Run now | Asks at once |
   | Search the web | Claude accounts only; billed extra |
   | At most requests per minute | 6 unless changed |
   | Enabled | Untick to pause |

4. **Give it input:** drag from another object's output dot to **In**, or type a
   value under *Inputs* in Properties.
5. **Allow** the request in the permission bar the first time.
6. Link **Out** to a **Text panel** to read the whole answer, and save the
   document to keep it.

The status line on the box says what is wrong, for example a missing account or a
refused key.

## Connect Gmail or Microsoft mail

Google and Microsoft require every application to identify itself with a
registration. You create your own once; FireCanvas ships none. The names of
buttons in their consoles change from time to time.

### Gmail

1. In the [Google Cloud console](https://console.cloud.google.com/) create a
   project and enable the **Gmail API**.
2. Configure the consent screen (*Google Auth Platform*) as **External**, and add
   your address.
3. Create an **OAuth client** of type **Desktop app**; copy its client ID and
   client secret.
4. Publishing status: an app left in **Testing** must be signed in again every 7
   days. Google's [verification exemptions](https://support.google.com/cloud/answer/13464323)
   cover personal use and fewer than 100 users; expect an "unverified app"
   warning unless the project is in Personal mode.
5. In FireCanvas: **Objects ▸ Mail accounts**, type **Google (Gmail)**, enter a
   name, the ID and the secret, **Add account**, then **Sign in** and finish in
   your browser.

FireCanvas asks to read your mail and to send mail (`gmail.readonly`,
`gmail.send`).

### Microsoft (Exchange Online, Outlook.com)

1. In the [Microsoft Entra admin center](https://entra.microsoft.com/) open
   **App registrations ▸ New registration**, and choose which accounts may use it.
2. Under **Authentication** add the platform **Mobile and desktop applications**
   with the redirect address `http://localhost`, and allow public client flows.
3. Under **API permissions** add the delegated Microsoft Graph permissions
   `User.Read`, `Mail.Read`, `Mail.Send` and `offline_access`. A work account may
   need an administrator's approval.
4. Copy the **Application (client) ID**.
5. In FireCanvas: **Objects ▸ Mail accounts**, type **Microsoft**, enter a name
   and the ID (and your directory ID for a single-organisation app), **Add
   account**, then **Sign in**.

This reaches Exchange Online and Outlook.com, not an Exchange server run on your
own premises.

## Email the menu and shopping list

In the *Healthy family menu* sample:

1. Add your account under **Objects ▸ Mail accounts** (the SMTP server is guessed
   from an `imap.` address; many providers need an app password).
2. Select each **Send email** box and enter the addresses in **To**.
3. Press **Send now**, and allow it the first time. The menu arrives with
   `menu.ics`: open it to import the week's meals into your calendar. Meal times
   and the first day are set on the **Menu calendar** object.

Tick *Send by itself when the content changes* to send each new menu without
pressing anything, while the document is open.

## Create your own objects

Write objects in TypeScript or JavaScript in the built-in editor, with
completion, error marking and go to definition. Give them properties and drag
handles, and reuse them across the drawing. No other software is needed.

![The script editor with completion](packaging/store/msstore/screenshots/5-script.png)

## Reports and printing

**Report** (next to Export) prints, or saves as PDF, PNG or Markdown:

- the elements you selected, from top to bottom; or
- with nothing selected, the whole drawing, following each branch of the links to
  its end, with indentation showing the tree.

Exported web apps have the same **Report** button (Shift+click selects there).

The **Report** object (Insert ▸ Data) makes a report of whatever you link into
it, again when that changes. Link its **Report file** to **Send email ▸
Attachments** to mail it. It needs the application window open.

## Results are kept

Saving a document also saves what each object last produced, so tables, answers
and linked boxes show it again when you reopen, even before you allow access or
while offline. Fuel prices are not kept (the provider does not allow it).

## Share a working web app

**Web app** (next to Export) writes your drawing and its objects to a single
HTML file that opens in a browser by double-clicking, with no server. Boxes run,
links carry values, properties and handles can be changed, and tables read CSV
and HTML. Whoever opens it types their own AI or service keys under **Keys**;
yours are never in the file.

**Files.** Browsers cannot open a path on a disk, so boxes that read a file ask
for it under **Files**: CSV, HTML, Excel (xlsx) and OpenDocument (ods) tables,
and other files up to 10 MB. Old Excel files (xls) need saving as xlsx.

**Mail.** To use Gmail or Outlook, open the app from a web address (host the
file on `https`, or serve it on your computer, for example with
`python3 -m http.server` and open `http://localhost:8000/…`). Under
**Accounts**, enter the client ID of your own app registration and sign in:

- **Google:** in Google Cloud, enable the Gmail API and make an OAuth client of
  type *Web application* with your app's origin as an authorised JavaScript
  origin. The sign-in lasts about an hour.
- **Microsoft:** in Microsoft Entra, register an app with the page's address as a
  *Single-page application* redirect URI and the delegated permissions
  `User.Read`, `Mail.Read` and `Mail.Send`.

The page asks before reading or sending mail, and forgets the sign-in when it is
closed or reloaded. Microsoft takes at most 3 MB of attachments.

The file does contain what is in your document, including property values such
as addresses and places, and saved AI answers: check before you share it, and
open only files you trust. Not available in the browser: password (IMAP/SMTP)
mail accounts, writing files and databases. Some web services refuse requests
from a page.

## Share and automate

- Export to PNG, JPEG, GIF, vector PDF or a self-contained web page.
- Documents are `.fcx` files.
- Use it without a window (`firecanvas run <command>`), or connect an agent
  through the built-in MCP server (`firecanvas --mcp`).

## Handy keys

| Keys | Action |
|---|---|
| V, R, O, L, I, P, T | Select, rectangle, ellipse, line, ink, path, text |
| Ctrl+Z, Ctrl+Shift+Z | Undo, redo |
| Ctrl+Shift+P | Search every command and change shortcuts |
| Middle-drag, or Space+drag | Pan |
| Mouse wheel | Zoom |

## Get FireCanvas

| System | How |
|---|---|
| Linux (Snap) | `sudo snap install firecanvas` |
| Linux | AppImage, `.deb`, `.rpm` or `.tar.gz` (x86_64 and ARM64) from [Releases](https://github.com/alfu32/firecanvas/releases/latest) |
| Windows 10 (1809) or later, 64-bit | `.msi`, setup `.exe` or `.msix` from Releases. The MSIX needs the [publisher certificate](packaging/windows/README.md) trusted first. Needs the WebView2 runtime (part of Windows 11) |
| macOS | Universal `.dmg` from Releases. It is signed with a self-signed certificate and not notarized, so macOS blocks it the first time: allow it under *System Settings ▸ Privacy & Security ▸ Open Anyway* (older macOS: right-click, *Open*) |

Screenshots were taken on Linux. The interface is in English.

## Your safety and privacy

> **Scripts are not sandboxed.** A document's scripts can act with your user
> rights, including reading the files that store your AI keys and mail
> passwords. Open only documents whose scripts you trust, and connect only
> agents you trust.

FireCanvas has no account, analytics, advertising or update check. Data leaves
your computer only through what your documents do. Keys and passwords are kept
on your computer, unencrypted. See the [privacy notice](PRIVACY.md).

Not available yet: capturing a rectangle, circle or freehand area of the screen.

## Help

Report problems and ideas in [Issues](https://github.com/alfu32/firecanvas/issues).
Issues are public: leave out personal data.

## License

Copyright © 2026 alfu32 / K3D0. All rights reserved. Proprietary software: no
right to repackage or redistribute. See [LICENSE](LICENSE).

---

## For developers (GitHub)

The source is visible here for transparency and collaboration with the
copyright holder; the [license](LICENSE) grants no right to repackage or
redistribute it.

### Layout

| Path | Content |
|---|---|
| `crates/firecanvas-core` | Document model, geometry, `.fcx` files, export |
| `crates/firecanvas-db` | Database connectors |
| `src-tauri` | Tauri backend: commands, permissions, script supervision, CLI and MCP |
| `ui` | React/TypeScript interface and canvas |
| `script-runtime` | Bun script host and the object API (`firecanvas.d.ts`, `PROTOCOL.md`) |
| `packaging` | Installers and store listings |
| `legacy` | The archived first version, not maintained |

### Build and run

Needs a stable Rust toolchain and [Bun](https://bun.sh). On Debian or Ubuntu:

```bash
sudo apt-get install libgtk-3-dev libgdk-pixbuf-2.0-dev libwebkit2gtk-4.1-dev \
  libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev

cd ui && bun install && bun run build && cd ..
cd script-runtime && bun install && bash build.sh && cd ..
cargo build -p firecanvas
./target/debug/firecanvas
```

A full debug build is large; `CARGO_INCREMENTAL=0
CARGO_PROFILE_DEV_DEBUG=0` keeps it small.

### Tests

```bash
cargo test -p firecanvas-core -p firecanvas-db -p firecanvas
cd ui && bunx --bun tsc -b && bun test
cd script-runtime && bun test
```

Database tests against network engines are ignored by default.

### Releases

Versions follow semantic versioning. Pushing a `vX.Y.Z` tag runs
[`release.yml`](.github/workflows/release.yml): Linux (x86_64, ARM64), macOS
universal, signed Windows packages, a snap, and `SHA256SUMS.txt`. Store uploads
are separate steps ([packaging/store](packaging/store/README.md)).

### Project documents

- [REQUIREMENTS.md](REQUIREMENTS.md): the original brief
- [DESIGN.md](DESIGN.md): architecture and behaviour
- [DECISIONS.md](DECISIONS.md): decision log
- [PROJECT-STATE.md](PROJECT-STATE.md): where things stand
- [AGENTS.md](AGENTS.md): working rules for coding agents
- Work is tracked in [GitHub issues](https://github.com/alfu32/firecanvas/issues)
