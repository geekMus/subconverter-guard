<div align="center">

# Subgate

**An independently implemented subscription conversion protection gateway and ops console built on the subconverter-compatible protocol.**

[![Quality Checks](https://img.shields.io/github/actions/workflow/status/geekMus/subgate/quality-checks.yml?branch=dev&style=flat-square&label=quality%20checks)](https://github.com/geekMus/subgate/actions/workflows/quality-checks.yml)
[![Docker Image](https://img.shields.io/badge/ghcr.io-geekmus%2Fsubgate-2496ed?style=flat-square&logo=docker&logoColor=white)](https://github.com/geekMus/subgate/pkgs/container/subgate)
[![License](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](./LICENSE)
[![Architecture](https://img.shields.io/badge/arch-linux%2Farm64-6b7280?style=flat-square&logo=linux&logoColor=white)](#docker-compose-recommended)
[![Rust](https://img.shields.io/badge/Rust-edition%202024-ce422b?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Vue](https://img.shields.io/badge/Vue-3-42b883?style=flat-square&logo=vue.js&logoColor=white)](https://vuejs.org)
[![TypeScript](https://img.shields.io/badge/TypeScript-6-3178c6?style=flat-square&logo=typescript&logoColor=white)](https://www.typescriptlang.org)
[![Bun](https://img.shields.io/badge/Bun-1.3-f472b6?style=flat-square&logo=bun&logoColor=white)](https://bun.sh)

Tech stack: Rust (Axum + Tokio + rusqlite) + Vue 3 + TypeScript + Vite 7 + Tailwind CSS v4 + Element Plus + Bun 1.3

[中文](README.md) | **English**

</div>

---

## Features

- **Dual-port isolation**: the public conversion entry (`HOST:PORT`, default `27100`) only serves subconverter-compatible read-only public APIs, a locally generated `/version`, `/healthz`, and a minimal public portal; the admin console, `/api/admin/*`, and `/metrics` listen only on `127.0.0.1:27101` (configurable) and return 404 / 403 on the public port.
- **Compatible public APIs with upstream adaptation**: proxies `/sub`, `/convert`, `/getprofile`, `/getruleset`, `/render`, etc. with CORS preflight; browser User-Agents are replaced with the Clash Verge Rev UA, `400 No nodes were found!` responses are automatically retried up to 3 times, and upstream Tokens are injected server-side. Admin paths such as `/readconf` can only be triggered from the console per backend.
- **Request audit & subscription recognition**: records real client IP with geolocation (public IPs are queried concurrently across multiple public providers and merged with weighted voting, cached for 30 days), User-Agent, `target`, the complete request URL (scheme, host, path and query; forwarded headers are trusted only when reverse-proxy IP passthrough is enabled), actual backend, every attempt, failover and cache status in real time; both the list and detail view expose and copy the complete request URL. Subscription URL, domain, ID, node count, traffic and expiry are extracted only when the backend returns a recognizable subscription profile. Supports filters (including request URL keywords), detail dialogs, 24-hour / 7-day trends and full streaming CSV / JSON export under the current filter (including a `request_url` column; CSV cells are prefixed to neutralize spreadsheet formulas).
- **Blacklist & access control**: IP, CIDR, domain (including subdomains), subscription URL, subscription ID and User-Agent rules; permanent or temporary blacklist entries, auto-ban, per-IP and per-subscription-ID rate limits; trusted reverse proxy IPs / CIDRs are configurable and default to `127.0.0.1,::1` only.
- **Multi-backend pool & failover**: weighted round-robin, least-latency, or sticky routing by subscription ID / URL / client IP; canary trials, error-aware retries with a total wait budget, health probing, automatic pause after consecutive failures with probe recovery, manual drain, and weight suggestions.
- **In-memory result cache**: caches successful conversions only in memory with configurable TTL, max entries, max body size and “serve stale cache when all backends fail”; identical concurrent requests are coalesced, with `x-subgate-cache` and `x-subgate-attempts` response headers.
- **Subscription snapshots & diffs**: stores original responses confirmed as subscriptions (gzip, plus AES-256-GCM when `SUBGATE_SECRET_KEY` is set), parses nodes, diffs added / removed / changed nodes against the previous version, and supports history switching, downloads, deletion and Webhook alerts.
- **Built-in converter hosting (Docker only)**: auto-connects to the local Docker socket and installs hosted converters from the official `tindy2013/subconverter` image only; supports blue-green updates and rollback, auto-update checks, logs, and per-instance network, static IP, mounts, ports, DNS, Hosts, environment variables and restart policy, registered automatically as protected managed backends.
- **Alerts & operations**: a dedicated Notifications page for generic / Feishu / WeCom / Telegram Webhooks (circuit open/recovery, full pool outage, subscription expiry/traffic, node changes) with test alerts; config import/export, admin audit log, storage usage and selective cleanup, Prometheus `/metrics` (admin port and login required) and GHCR version check.
- **Admin console**: Vue 3 + TypeScript + Tailwind CSS v4 + Element Plus with a flat console layout; light / dark / system themes with WCAG AA text and semantic-color contrast, mobile adaptation, accessible dialog and form names, field-level validation, custom site name and icon, version dialog and build-time embedded static assets.

---

## Screenshots

The UI follows the system theme by default and can be switched between light and dark in the top bar. Screenshots were captured from a local demo instance; all subscription URLs, domains, IPs and node details are fictional. The UI shown is Chinese.

### Desktop

| Public portal · Light (default) | Public portal · Dark |
| --- | --- |
| ![Public portal · Light](docs/screenshots/zh/desktop/portal-light.png) | ![Public portal · Dark](docs/screenshots/zh/desktop/portal-dark.png) |

| Overview | Request logs |
| --- | --- |
| ![Overview](docs/screenshots/zh/desktop/overview.png) | ![Request logs](docs/screenshots/zh/desktop/logs.png) |

| Subscriptions | Backends |
| --- | --- |
| ![Subscriptions](docs/screenshots/zh/desktop/subscriptions.png) | ![Backends](docs/screenshots/zh/desktop/backends.png) |

| Settings | Notifications |
| --- | --- |
| ![Settings](docs/screenshots/zh/desktop/settings.png) | ![Notifications](docs/screenshots/zh/desktop/notifications.png) |

| System | Blacklist |
| --- | --- |
| ![System](docs/screenshots/zh/desktop/system.png) | ![Blacklist](docs/screenshots/zh/desktop/blacklist.png) |

| Login | Converters |
| --- | --- |
| ![Login](docs/screenshots/zh/desktop/login.png) | ![Converters](docs/screenshots/zh/desktop/converters.png) |

### Mobile

> Captured at a 390×844 viewport (2x), covering the public portal, main console pages and login.

| Public portal · Light | Public portal · Dark |
| --- | --- |
| ![Mobile portal · Light](docs/screenshots/zh/mobile/portal-light.png) | ![Mobile portal · Dark](docs/screenshots/zh/mobile/portal-dark.png) |

| Overview | Request logs | Subscriptions |
| --- | --- | --- |
| ![Mobile overview](docs/screenshots/zh/mobile/overview.png) | ![Mobile request logs](docs/screenshots/zh/mobile/logs.png) | ![Mobile subscriptions](docs/screenshots/zh/mobile/subscriptions.png) |

| Backends | Settings | Login |
| --- | --- | --- |
| ![Mobile backends](docs/screenshots/zh/mobile/backends.png) | ![Mobile settings](docs/screenshots/zh/mobile/settings.png) | ![Mobile login](docs/screenshots/zh/mobile/login.png) |

---

## Quick Start

Requirements: Docker Compose v2 (production, `linux/arm64` image only); source development additionally needs Bun 1.3+ and Rust stable (edition 2024). If you need support for other operating systems/platforms or CPU architectures (for example `linux/amd64` or `linux/arm/v7`), please open a [GitHub Issue](https://github.com/geekMus/subgate/issues) to let us know.

### Docker Compose (recommended)

```bash
docker compose up -d

# Without ADMIN_PASSWORD, the default admin password is `password`; change it after first login
```

After startup:

- Subscription conversion entry: `http://<host>:27100/sub?target=clash&url=...`
- Admin console: `http://127.0.0.1:27101/admin/` (loopback only by default; use `ssh -L 27101:127.0.0.1:27101 user@server` for remote access)
- Admin password: without `ADMIN_PASSWORD` the default admin password is `password`; change it immediately under System → Admin password after first login (startup logs and the console keep reminding you).
- The backend list is empty on first startup: sign in and install a hosted converter on the Converters page, or add an external subconverter backend on the Backends page.

`docker-compose.yml` mounts the host Docker socket read-write (`rw`) by default (`/var/run/docker.sock`), auto-detects and connects to it, and auto-selects the default container network; mounting the Docker socket grants root-equivalent control and should only be used in trusted environments. Remove that mount or use the restricted `docker-socket-proxy` overlay (`docker-compose.managed.yml`) when it is not needed. See [docs/DEPLOY.md](docs/DEPLOY.md) (Chinese) for `docker run`, DPanel deployment, image defaults, password reset and upgrades.

### Source development

```bash
bun install --frozen-lockfile
bun run dev      # starts Vite and the Rust backend; default admin password in dev mode is pw
```

See [docs/development.md](docs/development.md) (Chinese) for the full development environment, commands and gates.

---

## Browser Support

The admin console is built with Vite targeting `es2022`:

| Browser | Minimum version |
| --- | --- |
| Chrome / Edge | 94 |
| Firefox | 93 |
| Safari | 15.4 |

Internet Explorer is not supported.

---

## Documentation

All documentation is written in Chinese and indexed in [docs/README.md](docs/README.md).

**Usage & deployment**

| Document | Contents |
| --- | --- |
| [docs/GUIDE.md](docs/GUIDE.md) | Features, environment variables, routing and cache, admin pages, admin API, metrics and alerts, storage, converter hosting |
| [docs/DEPLOY.md](docs/DEPLOY.md) | Production deployment: Docker Compose, `docker run`, DPanel, image defaults, upgrades and security boundaries |
| [docs/operations.md](docs/operations.md) | Image releases, date versioning, container updates, converter hosting operations, GitHub repository and workflows |

**Development**

| Document | Contents |
| --- | --- |
| [docs/development.md](docs/development.md) | Development entry: environment, commands, gates, layout, where to change things, build and release |
| [AGENTS.md](AGENTS.md) | Hard rules: branches, commits, UI acceptance baseline, GitHub Actions and release rules |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Contributor guide |
| [SECURITY.md](SECURITY.md) | Security policy, supported versions and vulnerability reporting |

---

## Contributing

Contributions are welcome — read [CONTRIBUTING.md](CONTRIBUTING.md) first.

- Bugs and feature ideas: use the [issue templates](.github/ISSUE_TEMPLATE).
- Pull requests: day-to-day work happens on `dev`; changes land on `main` through Pull Requests, and `bun run check`, `bun run check:rust` plus `bun run test` must pass.
- Security issues: report privately following [SECURITY.md](SECURITY.md); do not open a public issue.

---

## Disclaimer

Subgate is an independently designed and implemented subscription conversion protection gateway and ops console. It is not derived from any existing management panel, subscription conversion gateway or frontend template. References to subconverter describe the compatible converter protocol and engine image only; this project is not affiliated with or endorsed by the authors of [tindy2013/subconverter](https://github.com/tindy2013/subconverter).

- **Lawful use**: use this project in compliance with the laws and regulations of your jurisdiction; illegal use is strictly prohibited.
- **Use at your own risk**: the author is not liable for account bans, service interruptions, data loss or other direct or indirect losses caused by using this project.
- **Independent entity**: any activity carried out in the name of or based on this project is unrelated to the project and its developer; all disputes, losses and legal liabilities are borne by the party carrying them out.
- **Security boundary**: the admin console, database files and Docker socket mounts carry sensitive privileges; use them only in trusted environments and follow [SECURITY.md](SECURITY.md).
- **Upstream copyrights**: subconverter and third-party dependencies remain under their respective authors' copyrights and licenses; see [NOTICE](NOTICE).

---

## Versioning & License

- Versions are date-based: releases use `YYYY.MM.DD` (same-day releases increment to `.1`, `.2`, …) and development builds use `YYYY.MM.DD+dev`; the console, `/api/admin/me` and public `/version` share the same version.
- Merging image-affecting inputs into `main` triggers [.github/workflows/publish-image.yml](.github/workflows/publish-image.yml) to run checks and tests and publish the `linux/arm64` image `ghcr.io/geekmus/subgate`; see [docs/operations.md](docs/operations.md) for release details.
- This project is licensed under [MIT](LICENSE), permitting any use including commercial use, subject to the terms of the license. Third-party dependencies and the subconverter name belong to their respective owners; see [NOTICE](NOTICE).

---

## Star History

<a href="https://star-history.com/#geekMus/subgate&Date">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=geekMus/subgate&type=Date&theme=dark" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=geekMus/subgate&type=Date" />
   <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=geekMus/subgate&type=Date" />
 </picture>
</a>

---

<div align="center">

**If this project helps you, consider giving it a Star ⭐**

</div>
