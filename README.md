<div align="center">

<img src="src/lib/assets/notesdesk-mark.png" width="88" height="88" alt="NotesDesk logo">

# NotesDesk

**A fast, local-first study notes app for the desktop with a built-in AI side panel.**

[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-111111)](LICENSE)
[![Version](https://img.shields.io/badge/version-0.9.0-2563eb)](CHANGELOG.md)
[![Built with Tauri + Svelte + Rust](https://img.shields.io/badge/built%20with-Tauri%202%20%E2%80%A2%20Svelte%205%20%E2%80%A2%20Rust-111111)](#tech-stack--project-structure)

<br>

<img src="docs/screenshots/hero.png" width="900" alt="NotesDesk light note editor with KaTeX math and diagrams side by side with dark theme and AI side panel">

</div>

## What is NotesDesk?

**NotesDesk** is a derivative fork of [Thought Desk](https://github.com/kusule1351-hue/thought-desk) (created by Kusule, licensed under `AGPL-3.0-or-later`). It keeps local-first pages, courses, calendars, assignments, flashcards, databases, and the local SQLite database compatible (`app.thoughtdesk.desktop`), while adding a full **AI Side Panel** — native API streaming (Anthropic, OpenAI, Google Gemini, OpenAI-compatible NVIDIA NIM / Ollama / OpenRouter), in-panel model & reasoning-effort picking, Review/Live note editing, approval-gated Add-to-note with offline image import, embedded ChatGPT / Claude / Gemini web tabs, and custom browser/search tabs with YouTube playback and movable/resizable Picture-in-Picture (PiP).

See [`NOTICE.md`](NOTICE.md) and [`CHANGELOG.md`](CHANGELOG.md) for the full attribution notice and list of modifications.

---

## Built-in AI Side Panel

Open the AI panel on any note (`Ctrl+Shift+A` / `Cmd+Shift+A`, title-bar sparkle icon, `Ctrl+K`, or the empty-page **Ask AI** chip). Pick **right or left** dock placement, **push or overlay** layout, resize with drag/double-click reset, or keep it open alongside **Split View**.

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>Native API Chat &amp; Math/Code Rendering</strong><br>
      Stream answers from Anthropic, OpenAI, Google Gemini, or any OpenAI-compatible endpoint (NVIDIA NIM, Ollama, LM Studio, OpenRouter) with optional collapsible thought summaries and per-note SQLite history.<br><br>
      <img src="docs/screenshots/32-ai-api-chat.png" width="440" alt="NotesDesk API chat showing math formulas and Added to note state">
    </td>
    <td width="50%" valign="top">
      <strong>In-Panel Model &amp; Reasoning Effort Picker</strong><br>
      Switch providers/models mid-chat (<code>Ctrl+Shift+M</code>), star favorites, browse recents, refresh live model lists, and pick supported reasoning effort levels (<code>Auto</code> / <code>Low</code> / <code>Medium</code> / <code>High</code> / <code>Max</code>, <code>Ctrl+Shift+R</code>).<br><br>
      <img src="docs/screenshots/33-ai-model-effort-picker.png" width="440" alt="Model picker popover and reasoning effort selector inside the AI panel">
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>Edit Note Mode (Review Diff &amp; Live Mode)</strong><br>
      Switch to <strong>Edit note</strong> so the AI proposes structured <code>td-edit</code> block changes directly against your open note with inline green/red diff previews, per-op accept/reject, or single-undo Live streaming edits.<br><br>
      <img src="docs/screenshots/34-ai-edit-note-review.png" width="440" alt="Edit note Review diff showing inline preview and Apply/Reject controls">
    </td>
    <td width="50%" valign="top">
      <strong>Approval-Gated Add-to-Note &amp; Image Import</strong><br>
      Preview rendered Markdown, KaTeX math, tables, and extracted images before inserting at the cursor, end of note, or replacing selection. Images are imported offline into <code>Files</code> via SSRF-safe Rust fetches (<code>tdfile://</code>).<br><br>
      <img src="docs/screenshots/35-ai-add-to-note-popover.png" width="440" alt="Add to note approval popover with insertion target selector and image checkboxes">
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>Embedded ChatGPT / Claude / Gemini Web Tabs</strong><br>
      Each AI site runs in an isolated child webview with its own cookie database, zero Tauri IPC access, OAuth/CAPTCHA sub-frame &amp; popup handling, inline hover Add buttons, and Web diagnostics.<br><br>
      <img src="docs/screenshots/37-ai-web-signed-out.png" width="440" alt="Embedded Web mode showing ChatGPT login screen inside the side panel">
    </td>
    <td width="50%" valign="top">
      <strong>AI Panel in Split View</strong><br>
      Read two notes side by side while chatting with the AI panel, targeting whichever editor pane was focused last for insertions and edits.<br><br>
      <img src="docs/screenshots/39-ai-split-view.png" width="440" alt="Split View editor open alongside the AI side panel">
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>Browser / Search Tabs (<code>+ 🌐</code>) &amp; Website Add-to-Note</strong><br>
      Click <strong><code>+ 🌐</code></strong> next to <code>Gemini</code> to open closable browser tabs inside the panel: paste any HTTPS URL or run a DuckDuckGo search, use Back/Forward/Reload, and extract page text or images into notes.<br><br>
      <img src="docs/screenshots/40-ai-browser-tab.png" width="440" alt="Custom browser tab loaded alongside the 4 fixed AI tabs">
    </td>
    <td width="50%" valign="top">
      <strong>YouTube Media &amp; Movable / Resizable PiP</strong><br>
      Play YouTube videos inside a browser tab and click the <strong>PiP</strong> button to detach an always-on-top window (live GTK3 reparented WebView on Linux) you can drag, resize, and dock back without interrupting playback.<br><br>
      <img src="docs/screenshots/42-ai-youtube-pip.png" width="440" alt="Floating movable and resizable YouTube Picture-in-Picture window over notes">
    </td>
  </tr>
</table>

<details>
<summary>More AI Screenshots: Image Import, Browser Add-to-Note Popover &amp; AI Settings</summary>
<br>
<table>
  <tr>
    <td width="33%" align="center"><img src="docs/screenshots/36-ai-image-import.png" width="280" alt="AI image import into note"><br><sub>Offline image import</sub></td>
    <td width="33%" align="center"><img src="docs/screenshots/41-ai-browser-add-to-note.png" width="280" alt="Add to note popover from browser tab"><br><sub>Website Add-to-note preview</sub></td>
    <td width="33%" align="center"><img src="docs/screenshots/30-settings-ai.png" width="280" alt="Settings AI configuration"><br><sub>Settings -> AI</sub></td>
  </tr>
</table>
</details>

---

## Core Study & Notes Workspace

NotesDesk preserves all core local-first workspace features from Thought Desk (visual inventory in [`docs/screens.md`](docs/screens.md)):

<table>
  <tr>
    <td width="33%" valign="top">
      <strong>Home &amp; Courses Hub</strong><br>
      Recent pages, quick templates, course overview, and per-course workspaces.<br><br>
      <img src="docs/screenshots/01-home.png" width="290" alt="Home view">
    </td>
    <td width="33%" valign="top">
      <strong>Rich Note Editor</strong><br>
      TipTap v3 blocks, slash commands (<code>/</code>), templates, KaTeX math, code blocks, tables, callouts, and toggles.<br><br>
      <img src="docs/screenshots/11-note-editor.png" width="290" alt="Rich note editor with math and diagrams">
    </td>
    <td width="33%" valign="top">
      <strong>Databases</strong><br>
      Structured property schemas with table, board, and custom views embedded or standalone.<br><br>
      <img src="docs/screenshots/14-database-views.png" width="290" alt="Database table view">
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <strong>Calendar &amp; Assignments</strong><br>
      Schedule classes and deadlines alongside coursework checklists.<br><br>
      <img src="docs/screenshots/02-calendar.png" width="290" alt="Calendar view">
    </td>
    <td width="33%" valign="top">
      <strong>Spaced-Repetition Flashcards</strong><br>
      Automatic card collection from <code>::</code> definitions inside notes with deck review.<br><br>
      <img src="docs/screenshots/06-flashcards-review.png" width="290" alt="Flashcard review view">
    </td>
    <td width="33%" valign="top">
      <strong>Galaxy Graph &amp; Backlinks</strong><br>
      Interactive force-directed graph of linked notes, courses, and tags.<br><br>
      <img src="docs/screenshots/08-galaxy.png" width="290" alt="Galaxy knowledge graph">
    </td>
  </tr>
</table>

<details>
<summary>All Remaining Screens: Assignments, Courses, Files, Slash Menu, Starters, Search, Quick Capture, Split View, Themes, Export &amp; Settings</summary>
<br>
<table>
  <tr>
    <td width="25%" align="center"><img src="docs/screenshots/03-assignments.png" width="210" alt="Assignments"><br><sub>Assignments</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/09-courses-hub.png" width="210" alt="Courses hub"><br><sub>Courses hub</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/10-course-page.png" width="210" alt="Course page"><br><sub>Course page</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/04-files.png" width="210" alt="Files library"><br><sub>Files library</sub></td>
  </tr>
  <tr>
    <td width="25%" align="center"><img src="docs/screenshots/05-flashcards-list.png" width="210" alt="Flashcards list"><br><sub>Flashcards list</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/12-slash-menu.png" width="210" alt="Slash command menu"><br><sub>Slash menu</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/13-starters.png" width="210" alt="Starter templates"><br><sub>"Start with" templates</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/15-search-palette.png" width="210" alt="Search palette"><br><sub>Quick Search (Ctrl+K)</sub></td>
  </tr>
  <tr>
    <td width="25%" align="center"><img src="docs/screenshots/16-trash.png" width="210" alt="Trash view"><br><sub>Trash &amp; restore</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/17-quick-capture.png" width="210" alt="Quick Capture"><br><sub>Quick Capture</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/19-split-view.png" width="210" alt="Split view"><br><sub>Split View</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/20-export-menu.png" width="210" alt="Export menu"><br><sub>Export (Markdown / HTML)</sub></td>
  </tr>
  <tr>
    <td width="25%" align="center"><img src="docs/screenshots/21-theme-dark.png" width="210" alt="Dark theme"><br><sub>Dark theme</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/22-theme-paper.png" width="210" alt="Paper theme"><br><sub>Paper theme</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/23-theme-sage.png" width="210" alt="Sage theme"><br><sub>Sage theme</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/24-theme-custom.png" width="210" alt="Custom theme"><br><sub>Custom accent theme</sub></td>
  </tr>
  <tr>
    <td width="25%" align="center"><img src="docs/screenshots/25-settings-you-account.png" width="210" alt="Settings Account"><br><sub>Settings -> Account</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/26-settings-appearance.png" width="210" alt="Settings Appearance"><br><sub>Settings -> Appearance</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/27-settings-sidebar-writing-capture.png" width="210" alt="Settings Writing"><br><sub>Settings -> Writing</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/28-settings-calendar-reminders-courses.png" width="210" alt="Settings Calendar"><br><sub>Settings -> Calendar</sub></td>
  </tr>
  <tr>
    <td width="25%" align="center"><img src="docs/screenshots/29-settings-storage.png" width="210" alt="Settings Storage"><br><sub>Settings -> Storage</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/07-friends-local-only.png" width="210" alt="Friends local-only state"><br><sub>Friends (local-only)</sub></td>
    <td width="25%" align="center"><img src="docs/screenshots/18-welcome.png" width="210" alt="Welcome screen"><br><sub>Welcome flow</sub></td>
    <td width="25%" align="center"></td>
  </tr>
</table>
</details>

---

## Privacy & Security

- **Local-first storage:** Notes, courses, calendar items, flashcards, databases, and AI chat history live in your local SQLite database (`thoughtdesk.db` under `~/.local/share/app.thoughtdesk.desktop/` on Linux, or `THOUGHTDESK_DATA_DIR` if overridden).
- **OS Keyring for API keys:** Keys are handled only in Rust (`src-tauri/src/secrets.rs`) via your OS Secret Service (Keyring on Linux, Keychain on macOS, DPAPI on Windows). On Linux without a running Secret Service daemon, keys fall back to `secrets/` with owner-only `0o600` permissions. Keys never enter frontend JS state, chat history, or exports.
- **No background cloud/updater calls:** NotesDesk builds disable the upstream auto-updater and default cloud accounts/collaboration (Clerk, Supabase, Cloudflare relay) to **local-only**.
- **Explicit AI consent:** Note content is sent to an API provider only when you send a message with **Include note** enabled (or in **Edit note** mode). Web tabs never read or inject content into your notes without clicking an approval button (unless you explicitly turn on skip-preview in Settings).
- **Zero Tauri IPC on remote sites:** Embedded `ChatGPT`, `Claude`, `Gemini`, and browser tabs run inside isolated per-provider / browser data directories with strict `https:`/`http://localhost` navigation policies and zero `invoke()` capabilities. Inline Add-to-note scripts run inside an isolated WebKit script world with a per-webview random nonce and rate/size caps.
- Full audit details: [`docs/release-audit.md`](docs/release-audit.md) & [`SECURITY.md`](SECURITY.md).

---

## Install

Download unsigned prebuilt binaries for **v0.9.0** from [GitHub Releases](https://github.com/ashwin20051222/NotesDesk/releases/latest) (all artifacts are published with `SHA256SUMS`).

### Windows (`x86_64`)

- **Installer (`.exe`):** Download `NotesDesk-0.9.0-windows-x86_64-setup.exe` and run the NSIS installer (uses Microsoft Edge WebView2 on Windows 10/11 or installs the WebView2 Runtime bootstrapper automatically).
- **Portable (`.exe`):** Download `NotesDesk-0.9.0-windows-x86_64.exe` and run it directly without installation. Set `THOUGHTDESK_DATA_DIR` to keep your workspace database in a custom folder.
- *(If Windows SmartScreen warns on an unsigned binary, click **More info -> Run anyway**.)*

### Ubuntu / Debian (`.deb`)

```bash
sudo apt install ./NotesDesk-0.9.0-linux-x86_64.deb
```

### Arch Linux (`.pkg.tar.zst` / `PKGBUILD`)

Install the prebuilt package with `pacman`:

```bash
sudo pacman -U NotesDesk-0.9.0-linux-x86_64.pkg.tar.zst
```

Or build locally from [`packaging/arch/PKGBUILD`](packaging/arch/PKGBUILD):

```bash
cd packaging/arch
makepkg -si
```

### Linux AppImage

```bash
chmod +x NotesDesk-0.9.0-linux-x86_64.AppImage
./NotesDesk-0.9.0-linux-x86_64.AppImage
```

*(Ubuntu 22.04+ users running AppImages may need `sudo apt install libfuse2` if FUSE 2 is not installed.)*

### macOS (`Universal`: Apple Silicon & Intel)

1. Download `NotesDesk-0.9.0-macos-universal.dmg`, open it, and drag **NotesDesk** into **Applications**.
2. Since the DMG is unsigned, if Gatekeeper blocks the first launch, run:
   ```bash
   xattr -dr com.apple.quarantine /Applications/NotesDesk.app
   ```

### Verify Downloads (`SHA256SUMS`)

```bash
# Linux
sha256sum -c SHA256SUMS --ignore-missing

# macOS (after downloading the DMG + SHA256SUMS into the same folder)
shasum -a 256 -c <(grep macos-universal.dmg SHA256SUMS)
```

```powershell
# Windows (PowerShell)
Get-FileHash .\NotesDesk-0.9.0-windows-x86_64-setup.exe -Algorithm SHA256
```

---

## Build from Source

### Prerequisites

- **Node.js** 20+ (tested on Node 24) and npm
- **Rust** stable (`rust-version = "1.80"` in `src-tauri/Cargo.toml`)
- **Linux system libraries** (Arch / Ubuntu-Debian):
  - **Arch Linux:** `sudo pacman -S --needed webkit2gtk-4.1 gtk3 libsoup3 base-devel openssl librsvg`
  - **Debian / Ubuntu:** `sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev build-essential libssl-dev librsvg2-dev patchelf`
  - *(For API key storage via Secret Service, ensure `gnome-keyring` or `kwallet` is available; otherwise the `0o600` fallback file store is used automatically.)*

### Commands

```bash
git clone https://github.com/ashwin20051222/NotesDesk.git
cd NotesDesk
npm ci

# Run the desktop app in development mode
npm run app

# Or preview the UI with mock backend in a browser (supports ?mockWeb=1)
npm run dev

# Build a release binary without installers
npm run bundle -- --no-bundle
# Output: src-tauri/target/release/thought-desk
```

### Tests & Verification

```bash
npm run check                  # svelte-check + TypeScript
npm run i18n                   # translation key check
node --test tests/unit/*.mjs   # unit tests (browser tabs, edit engine, web extraction)
npm run e2e                    # Playwright E2E tests
cd src-tauri && cargo test     # Rust unit & SQLite migration tests
```

### Launch with Clean Demo Workspace

You can test NotesDesk in an isolated demo folder without touching your real notes:

```bash
python3 scripts/seed-demo.py /tmp/notesdesk-demo
THOUGHTDESK_DATA_DIR=/tmp/notesdesk-demo ./src-tauri/target/release/thought-desk
```

---

## Configuration & Optional Cloud Setup

- **`THOUGHTDESK_DATA_DIR`:** Override the workspace/database location (useful for portable installs or testing).
- **Optional Cloud Sync / Co-work:** Disabled by default so NotesDesk makes zero third-party cloud calls out of the box. If you want to self-host accounts and real-time collaboration using [`server/`](server/) and [`supabase/`](supabase/), supply your own build-time Vite variables (`VITE_CLERK_KEY`, `VITE_SUPABASE_URL`, `VITE_SUPABASE_KEY`, `VITE_COWORK_URL`). See [`supabase/SETUP.md`](supabase/SETUP.md).

---

## Keyboard Shortcuts

Generated from [`src/lib/shortcuts.svelte.ts`](src/lib/shortcuts.svelte.ts) (`Mod` = `Ctrl` on Linux/Windows, `Cmd` on macOS). All non-reserved shortcuts can be rebound in **Settings -> Keyboard**.

| Command | Group | Default Shortcut |
| :--- | :--- | :--- |
| Search notes & commands | General | `Mod+K` / `Mod+P` |
| New page | General | `Mod+N` |
| Quick Capture (global) | General | `Mod+Shift+Space` |
| Toggle sidebar | General | `Mod+\` |
| Toggle Split View | General | `Mod+Shift+\` |
| Toggle AI panel | General | `Mod+Shift+A` |
| Open AI model picker | General | `Mod+Shift+M` |
| Cycle AI reasoning effort | General | `Mod+Shift+R` |
| Switch theme | General | `Mod+Shift+L` |
| Open Settings | General | `Mod+,` |
| Keyboard Shortcuts help | General | `Mod+/` |
| Navigate back / forward | General | `Alt+ArrowLeft` / `Alt+ArrowRight` |
| Zoom in / out / reset | General | `Mod+=` / `Mod+-` / `Mod+0` |
| New / close editor tab | Tabs | `Mod+T` / `Mod+W` |
| Next / previous editor tab | Tabs | `Mod+Tab` / `Mod+Shift+Tab` |
| Go to Home / Assignments / Calendar / Files / Flashcards / Friends / Galaxy | Navigation | `Mod+1` .. `Mod+7` |
| Calendar prev / next / today | Calendar | `ArrowLeft` / `ArrowRight` / `T` |

---

## Tech Stack & Project Structure

- **Frontend:** Svelte 5, TypeScript, Vite, TipTap v3, KaTeX, d3-force, Yjs
- **Backend:** Tauri 2, Rust, `rusqlite` (bundled SQLite), `reqwest` (rustls), WebKitGTK 4.1 (`webkit2gtk`) + GTK3 on Linux

```text
NotesDesk/
├── src/                      # Svelte 5 app (editor, views, databases, AI panel UI)
│   └── lib/ai/               # API chat, model/effort picker, edit engine, web tabs & PiP UI
├── src-tauri/src/            # Rust Tauri backend (SQLite, files, keyring, AI SSE, child webviews, PiP)
├── packaging/                # Arch PKGBUILD and Freedesktop desktop entry
├── tests/                    # Unit tests & Playwright E2E suite
├── scripts/                  # Demo workspace generator (seed-demo.py)
├── server/ & supabase/       # Optional self-hosted collaboration relay & DB schema (AGPL source)
└── docs/                     # AI panel docs, design specs, audit report, and screenshots
```

---

## Known Limitations

- **Google sign-in inside embedded webviews:** Google may reject OAuth inside embedded ChatGPT/Claude WebKitGTK views with *"This browser or app may not be secure"*. Use email code sign-in for ChatGPT/Claude or sign in inside the Gemini tab (documented in [`docs/ai-panel.md`](docs/ai-panel.md)).
- **Wayland window positioning:** Under Wayland, compositor policies may constrain programmatic child/PiP window placement; dragging and resizing via the PiP window title bar / borders works natively.
- **PDF export:** Currently implemented for Windows; Linux/macOS support Markdown and HTML export.
- **Auto-updater & signing:** Upstream GitHub auto-updating is disabled in NotesDesk; builds from source or local artifacts are unsigned.

---

## Contributing, Security & License

- **Contributing:** PRs, bug reports, and translations are welcome — see [`CONTRIBUTING.md`](CONTRIBUTING.md). All contributions follow `AGPL-3.0-or-later`.
- **Security:** See [`SECURITY.md`](SECURITY.md) for private vulnerability reporting.
- **License:** Licensed under [GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`)](LICENSE).
- **Acknowledgements:** Upstream **Thought Desk** by Kusule (`https://github.com/kusule1351-hue/thought-desk`), plus Tauri, Svelte, TipTap, ProseMirror, KaTeX, SQLite/`rusqlite`, and `d3-force`.
