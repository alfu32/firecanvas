# FireCanvas privacy notice

Last updated: 30 November 2026. Publisher: alfu32 / K3D0.

## In short

FireCanvas is a desktop application. The publisher runs no server for it and
receives nothing from it: there is no account, analytics, telemetry,
advertising or update check in the application. Your data leaves your computer
only through what you set up or run in your documents.

## What stays on your computer

**A saved document contains results**: what objects last produced, which can
include email messages, query results, file contents and AI answers. Check it
before you share the file.

| Data | Where |
|---|---|
| Documents (`.fcx`) | Where you save them. They hold your drawings, object scripts and property values, database connection definitions, permissions asked for, places you picked, and results objects keep, such as AI answers and snapshots. Check a document before you share it |
| AI keys, mail passwords and sign-ins, and web service keys | `ai-accounts.json`, `mail-accounts.json` and `api-keys.json` in the application's settings folder, readable by your user account only on Linux and macOS. They are not written into documents. They are stored unencrypted |
| Permissions you granted | `permissions.json` in the settings folder, per document path |
| Recent files, theme, icon style, shortcuts | The application's local web storage |
| Map tiles you looked at | Your cache folder, kept to avoid fetching them again |
| The script runtime | A copy in your cache folder |

The settings folder is `~/.config/firecanvas` on Linux (inside the snap's own
home for the snap), `~/Library/Application Support/firecanvas` on macOS and
`%APPDATA%\firecanvas` on Windows.

## Screenshots

FireCanvas looks at other windows only while you have the screenshot picker open,
to list them and show previews. A picture you choose is stored in the document,
so check it before you share the file. Scripts, the command line and the MCP
server cannot take screenshots.

## Exported web apps

A web app file holds your document's drawing, objects, property values and saved
results (not your keys, passwords or database connections). Opened in a browser
it sends data only where its objects do, with the keys typed there; keys stay in
that browser tab, or in the browser's storage if "remember" is chosen.

Files chosen under *Files* are read in the page and are sent only where its
objects send them. Under *Accounts*, signing in sends you to Google or
Microsoft; Google's sign-in script is then loaded from `accounts.google.com`.
The page keeps the sign-in in memory only, and the client IDs you typed in the
browser's storage. After asking you, objects can read that account's mail and
send as you; mail they read is shown and may be kept in the page's browser
storage. Every script in the page can reach what you give it.

## When data is sent elsewhere

When you use the location map, and when an object in a document sends data.

**Location map.** Opening *Pick on the map* fetches the map from OpenStreetMap
(`tile.openstreetmap.org`); searching, and accepting a point without a name,
asks its search service (`nominatim.openstreetmap.org`). They receive your IP
address, the application's name, the area you look at, what you type in the
search and the point you choose. The
[OpenStreetMap Foundation privacy policy](https://osmfoundation.org/wiki/Privacy_Policy)
applies. The chosen place is saved in the document, and objects linked to it
receive it.

Through the built-in interfaces
below, a document first asks your permission:

- **Web requests**: the address you allow receives what the script sends.
- **Fuel prices**: Google receives your API key, the chosen location and search
  radius, under the [Google privacy policy](https://policies.google.com/privacy)
  and your Google Maps Platform terms; requests may be billed to you.
- **Databases**: the server in the connection receives the queries.
- **AI agent**: the provider (or server) of the account you chose receives your
  key, the task and each input, which may contain personal data. With *Search
  the web* the provider also searches for what the task needs, which can include
  what the input says, such as your location. That provider's
  terms and privacy policy apply, and it may charge you.
- **Gmail and Microsoft accounts**: you sign in on the provider's own page, with
  your own app registration. FireCanvas keeps the resulting token on your
  computer and uses it to read the folder an email box names and to send what a
  send box is given. Mail goes between your computer and Google or Microsoft;
  the publisher receives nothing. Their privacy policies apply. You can withdraw
  access in your Google or Microsoft account settings.
- **Sending email**: the subject, text and attachments you connect go to the
  recipients you enter, through your mail provider's server. Those recipients may
  be third parties.
- **Email**: FireCanvas signs in to your IMAP server and reads matching
  messages without changing the mailbox. The messages are then available to the
  objects you connect, including ones that send data elsewhere. Linking an email
  box to an AI agent sends message content to the AI provider.

**Scripts are not sandboxed.** A script can use the script runtime's own network
and file functions without asking, and can read any file your user account can,
including the account files above. Open only documents whose scripts you trust.

The command line and the MCP server (`firecanvas run`, `firecanvas --mcp`) run
the same scripts; an agent you connect over MCP can read and change documents
and run code as you.

## Other parties

The application window uses your system's web component (WebView2 on Windows,
WebKit on Linux and macOS), and app stores through which you install
FireCanvas collect data under their own policies.

## Removing your data

Delete accounts and keys under Objects ▸ AI accounts, Mail accounts and API keys, revoke
permissions under Data access, and delete the settings folder and your
documents. Uninstalling may leave the settings folder behind.

## Contact

Questions: <https://github.com/alfu32/firecanvas/issues>. Issues there are
public, so do not include personal data.
