# Security Policy

## Supported Versions

Security fixes are applied to the latest release and `main`.

| Version | Supported |
| :--- | :--- |
| Latest release (`v0.1.x`) | Yes |
| Older releases | No — please upgrade first |

## Reporting a Vulnerability

Please **do not open public GitHub Issues or Discussions** for unpatched security vulnerabilities.

Report security issues privately through **GitHub Security Advisories**:

**[Report a vulnerability on GitHub](https://github.com/qybaihe/skyphone/security/advisories/new)**

Include the affected version/commit, platform, reproduction steps or proof of concept, and potential impact. We aim to acknowledge reports within 72 hours and will coordinate disclosure with you once a fix is available.

## Credential Storage & Handling

- **Local storage:** OAuth credentials obtained via `skyphone login` (or imported with `skyphone login --import-codex`) are stored locally in `~/.skyphone/auth.json`. On Unix/macOS, `skyphone` writes credentials atomically with file permissions **`0600`** (owner read/write only) and sets `~/.skyphone/` to **`0700`**.
- **Custom path:** You can override the credential file location with `--auth-file <path>` or `SKYPHONE_AUTH_FILE`. Keep custom paths protected with equivalent permissions.
- **No token printing:** `skyphone login --status` shows your plan, expiry, and credential file path, and never prints raw access or refresh tokens.
- **Logout:** `skyphone logout` deletes managed credentials inside `~/.skyphone/` and refuses to delete external `--auth-file` paths (such as `~/.codex/auth.json`).
- **When reporting bugs:** Always redact tokens, cookies, email addresses, and personal screen contents. **Never paste `auth.json`, access tokens, or refresh tokens** into issues, pull requests, logs, or community posts.

## Operational Security Notes

- **Authorized use only:** `skyphone` intentionally adds no confirmation prompts, app allowlists, or rate limits — if ADB (or WDA) can mirror a screen, the model can operate it. Run it only on devices and accounts you own or are authorized to control, and keep `Ctrl+C` / `skyphone stop --all` within reach.
- **Loopback by default:** Browser OAuth callbacks (`localhost:1455`) and the optional local HTTP API (`skyphone serve`, default `127.0.0.1:8787`) bind to loopback.
- **Local HTTP API authentication & DNS rebinding protection:** Loopback binding alone does not stop other local processes or malicious web pages (via DNS rebinding or cross-site requests) from reaching a local port. `skyphone serve` therefore requires `Authorization: Bearer <token>` on `/v1/sessions`, `/v1/notifications`, `/v1/tasks`, and `/stop`, and validates `Host` and `Origin` headers on every request (including `/healthz`, which stays token-free for local readiness probes). Pass a strong secret via `--token` or `SKYPHONE_SERVE_TOKEN`, or let `skyphone serve` generate a one-time random token printed once at startup; treat the token like a password and never commit or share it. Avoid binding `--addr` to `0.0.0.0` or LAN interfaces on untrusted networks; if you must, supply a strong explicit token and restrict access with a firewall.
- **Verified server binary:** `scrcpy-server` v5.1 is downloaded on first use with SHA-256 checksum verification before being pushed to a device.
