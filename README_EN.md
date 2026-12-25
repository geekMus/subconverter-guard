<p align="center">
  <img src="src/web/assets/brand-mark.svg" width="104" height="104" alt="Subgate logo">
</p>

<h1 align="center">Subgate</h1>

<p align="center"><strong>An independently implemented subscription conversion protection gateway and ops console built on the subconverter-compatible protocol.</strong></p>

<div align="center">

[![Docker Image](https://img.shields.io/badge/ghcr.io-geekmus%2Fsubgate-2496ed?style=flat-square&logo=docker&logoColor=white)](https://github.com/geekMus/subgate/pkgs/container/subgate)
[![License](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](./LICENSE)
[![Rust](https://img.shields.io/badge/Rust-edition%202024-ce422b?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Vue](https://img.shields.io/badge/Vue-3-42b883?style=flat-square&logo=vue.js&logoColor=white)](https://vuejs.org)
[![TypeScript](https://img.shields.io/badge/TypeScript-6-3178c6?style=flat-square&logo=typescript&logoColor=white)](https://www.typescriptlang.org)
[![Bun](https://img.shields.io/badge/Bun-1.3-f472b6?style=flat-square&logo=bun&logoColor=white)](https://bun.sh)

Tech stack: Rust (Axum + Tokio + rusqlite) + Vue 3 + TypeScript + Vite 7 + Tailwind CSS v4 + Element Plus + Reka UI + markdown-it / md-editor-v3 + Bun ≥1.3.14

UI and API copy is bilingual (Chinese and English, Chinese default); the public page and admin top bar provide a persisted language switch, and the server localizes error and message fields from `Accept-Language`.

[中文](README.md) | **English**

</div>

---

## Features

- **Dual-port isolation**: the public entry (default `27100`) serves only compatible public APIs, a locally generated `/version`, `/healthz`, the public page, same-site short links and private aggregation subscriptions; the admin console, `/api/admin/*` and `/metrics` listen only on `127.0.0.1:27101` (configurable) and return 404 / 403 on the public port. The public page, conversion API, short links and aggregation subscriptions can be toggled independently; disabling one returns 404 for its entrypoints while keeping data and configuration.
- **Public page**: a standalone lightweight Vue 3 page with light/dark themes and a top "Convert / Inspect" switcher. The converter is a single-column form plus result card that prefers short links and hides the original URL; advanced settings stay collapsed in three groups with per-field help, and output types are grouped by popular clients, other clients and node link formats. The inspector loads lazily and shares the admin workbench and report: no source is selected by default, and users can pick a published rule config, enter a rule URL, or upload a rule file to start immediately; reports open in a centered dialog on desktop and a near-fullscreen inset dialog on mobile (12px margins, fixed header/footer, scrollable body). Announcements published from the admin console appear above the content with important / warning / info / success levels, optional start and end times, at most three visible at once with an expand control, and dismissal remembered per content fingerprint so an edited title, body or level shows again. Bodies render safe Markdown (headings, lists, quotes, code, tables, images and links); links open in a new tab and raw HTML is never executed. Read-only attribution is injected without affecting layout.
- **Announcements and Markdown**: System → Announcements supports create, edit, enable/disable, delete, level, start/end windows and a public-page preview; up to 20 items, 120-character titles and 4000-character bodies, and non-dismissible announcements require an end time. The body uses the md-editor-v3 editor with live preview; desktop keeps the full toolbar while phones and tablets keep only preview and catalog so tapping a toolbar button never focuses an input. Date/time selection uses the Reka UI calendar with hour/minute selects instead of native date inputs. Announcements live in `settings.announcements`; the public API only returns enabled items inside their window, sorted important → warning → info → success.
- **Compatible public APIs with upstream adaptation**: proxies `/sub`, `/convert`, `/getprofile`, `/getruleset`, `/render`, `/sub2clashr`, `/surge2clash`, `/qx-rewrite` and `/qx-script` with CORS preflight; browser User-Agents are replaced with Clash Verge Rev, `400 No nodes were found!` responses are retried up to 3 times, and upstream tokens are injected server-side. Another Subgate instance can be added directly as a backend (finite chaining, internal forwarding depth up to 16). Upstream management paths such as `/readconf` are not exposed and return 403 on the public port.
- **Rule management and rule inspection**: rules live in `dynamicRules`, each keeping its source, static entries / policy groups, its own dynamic post-processing profile and publish status; a deletable "CM 动态增强规则" (CM Enhanced Dynamic Rule, built on CM / ACL4SSR Online Full CF with dynamic adjustments) ships as the default rule and can be restored at any time: if missing it is rebuilt from the template, if present it is reset and re-added to the rule configs, and older stored names migrate without overwriting custom names. Rule names are limited to 200 characters. New rules can be parsed from rule configs or an external URL, edited, validated in real time, previewed as Clash / FlClash output, published, and optionally added to rule configs; published rules are rendered on demand at `/__sg/rules/<id>.ini` (ETag / 304). Rule inspection has no internal/external switch: pick from the rule library or rule configs, enter an external URL, or upload / paste content (≤1 MB) and get feature profiles, Mainland China routing mode, regional routing, target roles, policy groups and searchable rule details — all derived from the analyzed content. The admin console and public page share the same inspection components.
- **Dynamic region groups**: region groups are created only for countries that actually have nodes, using a unified ISO 3166-1 lexicon (250 entries with flags, names and city/airport aliases); empty template groups and their selector references are pruned, the auto-select group is built from dynamic region groups only, and a fallback group appears only when unmatched nodes exist. Nodes without a usable name signal can use server-IP geolocation enrichment (DNS and result caches, concurrency and timeout budgets, CDN/Anycast answers ignored, name-first or geo-first conflict policy); results participate in cache keys and the latest 24 aggregate diagnostics stay in memory without node names or addresses.
- **Network settings**: System → Network Settings offers three outbound modes — System proxy, Direct and Proxy. System proxy follows `HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY` / `NO_PROXY`; Direct ignores every proxy; Proxy uses a fixed http / https / socks5 / socks5h address (credentials allowed) with an optional bypass list (domains, subdomains, IPs, CIDR). Saving rebuilds client pools immediately and all outbound HTTP(S) requests follow the selected mode; loopback, private networks, local hostnames, bypass entries and Docker internal traffic always connect directly. "Test connection" probes fixed targets with the unsaved settings and reports status, latency, failure reason, exit IP and the detected system proxy environment variables.
- **Request audit and subscription recognition**: records real client IP with geolocation, User-Agent, `target`, complete request URL, actual backend, every attempt, failover and cache status in real time; Subscription Insights aggregates requests, node counts, traffic usage, expiry and trends per subscription with filters and sorting. Only the subscription URL, domain, ID and traffic/expiry summary are extracted from recognizable responses — node content, full responses and snapshots are never stored.
- **Access control**: IP, CIDR, domain, subscription URL, subscription ID and User-Agent blacklists (permanent / temporary, auto-ban) plus per-IP and per-subscription-ID rate limits; trusted reverse proxies default to `127.0.0.1,::1` only.
- **Multi-backend pool and result cache**: weighted round-robin, least-latency, or sticky routing by subscription ID / URL / client IP; canary trials, error-aware retries with a total wait budget, health probing, automatic pause after consecutive failures with probe recovery, manual drain and weight suggestions. Backend request building, token injection and probe contracts sit behind an adapter (built-in `subconverter`). Successful conversions are cached in memory only with configurable TTL, max entries, max body size and "serve stale when all backends fail"; identical concurrent requests are coalesced, with `x-subgate-cache` and `x-subgate-attempts` response headers.
- **Node masking mode**: the gateway fetches the real subscription, generates a request-scoped fake subscription in memory, and the backend only pulls `/__sg/f/<token>` with fake nodes and URLs. Responses are restored locally by target format and fake data is destroyed immediately. The Node Masking page shows live stages and recent tasks, and task details open a Git-style diff with restore verification (full values are never shown).
- **Subscription aggregation (private distribution)**: manage sources and aggregation profiles — per-source User-Agent, notes, enable/disable, automatic refresh (360 minutes by default, per-source overrides down to 1 minute) and captured errors; profiles filter nodes by include/exclude keywords (informational nodes skipped, duplicate names numbered), can generate common region groups plus Select / URL-test groups, and expose a private `/agg/<token>` subscription in Clash / Mihomo YAML that never appears on the public page.
- **Managed converters (Docker only)**: connects to the local Docker socket and ships the community `asdlokj1qpi23/subconverter` image (Sing-box / Clash Meta and anytls, mieru, hysteria2, tuic support, custom tags and mirror prefixes), with blue-green updates and rollback, automatic update checks, logs, and per-instance network, static IP, mounts, ports, DNS, Hosts, environment variables and restart policy.
- **Alerts and operations**: a dedicated Alerts page for generic webhooks (circuit break, recovery, whole-pool failure) with test delivery; config import/export, admin audit log, storage overview and cleanup, Prometheus `/metrics` (admin port, authenticated) and GHCR version checks.
- **Admin console**: Vue 3 + TypeScript + Tailwind CSS v4 + Element Plus + Reka UI; announcement bodies use the md-editor-v3 Markdown editor and date/time selection uses Reka UI calendar and time selects; light/dark/system themes, desktop/tablet/mobile layouts, field-level validation, custom site name and icon, version dialog and build-time asset embedding.

---

## Screenshots

System theme is followed by default, and light/dark can be switched from the top bar. Screenshots come from a local demo instance; subscription links, domains, IPs and node details are fictional.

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

| Public Service Settings · Light | Public Service Settings · Dark |
| --- | --- |
| ![Public Service Settings · Light](docs/screenshots/zh/desktop/public-page-light.png) | ![Public Service Settings · Dark](docs/screenshots/zh/desktop/public-page-dark.png) |

### Mobile

> Captured at a 390×844 viewport (2x), covering the public portal, main console pages and login.

| Mobile portal · Light | Mobile portal · Dark |
| --- | --- |
| ![Mobile portal · Light](docs/screenshots/zh/mobile/portal-light.png) | ![Mobile portal · Dark](docs/screenshots/zh/mobile/portal-dark.png) |

| Overview | Request logs | Subscriptions |
| --- | --- | --- |
| ![Mobile overview](docs/screenshots/zh/mobile/overview.png) | ![Mobile request logs](docs/screenshots/zh/mobile/logs.png) | ![Mobile subscriptions](docs/screenshots/zh/mobile/subscriptions.png) |

| Backends | Settings | Login |
| --- | --- | --- |
| ![Mobile backends](docs/screenshots/zh/mobile/backends.png) | ![Mobile settings](docs/screenshots/zh/mobile/settings.png) | ![Mobile login](docs/screenshots/zh/mobile/login.png) |

| Mobile Public Service Settings · Light | Mobile Public Service Settings · Dark |
| --- | --- |
| ![Mobile Public Service Settings · Light](docs/screenshots/zh/mobile/public-page-light.png) | ![Mobile Public Service Settings · Dark](docs/screenshots/zh/mobile/public-page-dark.png) |

---

## Quick Start

Docker Compose v2 is required for production (buildx produces a `linux/amd64` (x86_64) / `linux/arm64` / `linux/386` (32-bit x86) / `linux/arm/v7` multi-arch manifest, so `docker pull` picks the right one); source development needs Bun ≥1.3.14 and Rust stable (edition 2024). For other architectures (e.g. `linux/arm/v6`), please open a [GitHub Issue](https://github.com/geekMus/subgate/issues).

### Docker Compose (recommended)

```bash
docker compose up -d
```

After startup:

- Public page: `http://<host>:27100/` (always uses same-site `/sub`, short links at `/d/<code>`)
- Conversion endpoint: `http://<host>:27100/sub?target=clash&url=...`
- Admin console: `http://127.0.0.1:27101/admin/` (loopback only by default; prefer `ssh -L 27101:127.0.0.1:27101 user@server` for remote access)
- Admin password: without `ADMIN_PASSWORD` the image uses a fixed initial password — change it under Security → Admin Password right after the first login; startup logs and the console keep reminding you until it is changed.
- The backend pool starts empty: install a managed converter or add an external subconverter / Subgate backend.

`docker-compose.yml` mounts the host Docker socket read-write so converter hosting works out of the box. Mounting the Docker socket grants host-root-equivalent control — only do this in trusted environments, or use the restricted `docker-socket-proxy` overlay (`docker-compose.managed.yml`). See [docs/DEPLOY.md](docs/DEPLOY.md) for `docker run`, DPanel, image defaults and upgrades.

### Source development

```bash
bun install --frozen-lockfile
bun run dev      # starts Vite and the Rust backend; dev admin password is pw
```

The public page and admin console are reachable at `http://127.0.0.1:27100/` and `http://127.0.0.1:27101/admin/` (also from the LAN by default). Editing `src/web/**`, `src/public/**` or `server/**` hot-reloads or rebuilds automatically. Set `ADMIN_PASSWORD` before sharing the LAN, or `ADMIN_HOST=127.0.0.1` for loopback-only access. Full setup, commands and gates: [docs/development.md](docs/development.md).

---

## Browser Support

Both the console and the public page are built with Vite targeting `es2022`:

| Browser | Minimum |
| --- | --- |
| Chrome / Edge | 94 |
| Firefox | 93 |
| Safari | 15.4 |

Internet Explorer is not supported.

---

## Documentation

**Usage and deployment**

| Document | Contents |
| --- | --- |
| [docs/GUIDE.md](docs/GUIDE.md) | Features, environment variables, routing and cache, console pages, announcements and Markdown, admin API, metrics and alerts, storage, converter hosting |
| [docs/DEPLOY.md](docs/DEPLOY.md) | Production deployment: Docker Compose, `docker run`, DPanel, image defaults, upgrades and security boundaries |
| [docs/operations.md](docs/operations.md) | Image releases, date versioning, container updates, converter operations, repository workflows |

**Development**

| Document | Contents |
| --- | --- |
| [docs/development.md](docs/development.md) | Dev entry: environment, commands, gates, layout and where to change what |
| [AGENTS.md](AGENTS.md) | Hard rules: branch/commit policy, UI acceptance baseline, GitHub Actions and release rules |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Contribution guide |
| [SECURITY.md](SECURITY.md) | Security policy and vulnerability reporting |

All documents are indexed in [docs/README.md](docs/README.md).

---

## Contributing

Contributions are welcome — read [CONTRIBUTING.md](CONTRIBUTING.md) first.

- Bugs and feature requests: use the [issue templates](.github/ISSUE_TEMPLATE).
- Pull requests: work on `dev`, merge into `main` through a Pull Request, and make sure `bun run check`, `bun run check:rust` and `bun run test` pass.
- Security issues: report privately per [SECURITY.md](SECURITY.md); do not open a public issue.

---

## Disclaimer

This project is an independently designed and implemented subscription conversion protection gateway and ops console. It is not a derivative of any existing panel, gateway or frontend template. References to subconverter describe only the compatible converter protocol and engine images; there is no affiliation or endorsement with the [tindy2013/subconverter](https://github.com/tindy2013/subconverter) authors or community image maintainers such as `asdlokj1qpi23/subconverter`.

- **Compliance**: use this project in compliance with applicable laws and regulations; any illegal use is strictly prohibited.
- **At your own risk**: the authors are not liable for account bans, service interruptions, data loss or any direct or indirect damage caused by using this project.
- **Independent entity**: any activity carried out in the name of, or based on, this project is unrelated to the project and its developers.
- **Security boundary**: the admin console, database files and Docker socket mounts carry sensitive permissions; deploy only in trusted environments and follow [SECURITY.md](SECURITY.md).
- **Upstream copyright**: `subconverter` and third-party dependencies remain under their respective licenses; see [NOTICE](NOTICE).

---

## Versioning & License

- Versions use a pure date format: releases are `YYYY.MM.DD` (the same day increments `.1`, `.2`…), development builds are `YYYY.MM.DD+dev`, and the UI, `/api/admin/me` and the public `/version` share the same value.
- Merging into `main` with image-affecting changes makes [.github/workflows/publish-image.yml](.github/workflows/publish-image.yml) run checks and tests, then publish the `linux/amd64` / `linux/arm64` / `linux/386` / `linux/arm/v7` multi-arch image for `ghcr.io/geekmus/subgate` (amd64 / arm64 on native runners, 386 / armv7 cross-compiled with Dockerfile.cross, no QEMU); see [docs/operations.md](docs/operations.md).
- Licensed under [MIT](LICENSE); third-party and `subconverter` attribution is listed in [NOTICE](NOTICE).
