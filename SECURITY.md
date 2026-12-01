# Security Policy

## Reporting a Vulnerability

If you discover a security or privacy vulnerability in **NotesDesk**, please **do not open a public GitHub issue**. Instead, use GitHub's **"Report a vulnerability"** (Private Vulnerability Reporting) button on the **Security** tab of `ashwin20051222/NotesDesk`.

## Security Design Overview

- **Local-first storage:** Notes, courses, calendars, flashcards, databases, and AI chat history are stored locally in SQLite (`thoughtdesk.db`) inside your app data directory (`~/.local/share/app.thoughtdesk.desktop/` on Linux, or `THOUGHTDESK_DATA_DIR` if set).
- **API key storage:** Provider API keys are stored only in the Rust process and persisted in the OS keyring (`Secret Service` on Linux, Keychain on macOS, DPAPI on Windows). On Linux without a running Secret Service daemon, keys fall back to `secrets/` with owner-only `0o600` permissions. Keys are never exposed to web content or Playwright mocks in release builds.
- **Zero unrequested network calls:** Default builds disable the upstream auto-updater and cloud accounts/sync. Network requests go only to AI providers you explicitly configure and query, or web sites you open inside an isolated Web mode tab.
- **Image import SSRF guard:** Remote image imports fetched by the AI add-to-note pipeline validate HTTPS targets, resolve DNS against private/loopback/link-local IP ranges on every redirect hop, cap downloads at 25 MB, and verify raster magic bytes before saving under `files/`.
- **Strict WebView isolation:** Embedded AI Web tabs (`ChatGPT`, `Claude`, `Gemini`) run in per-provider child webviews with zero Tauri IPC access and domain allow-lists.

