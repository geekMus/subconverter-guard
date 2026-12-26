<p align="center">
  <img src="src/web/assets/brand-mark.svg" width="104" height="104" alt="Subgate logo">
</p>

<h1 align="center">Subgate</h1>

<p align="center"><strong>An independently implemented subscription conversion protection gateway and ops console for the subconverter protocol.</strong></p>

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

## What Subgate is

Subgate sits between clients and subconverter. It handles request auditing, access control, backend routing, caching and result protection, and ships a public conversion page, a rule center, announcements and an operations console.

- **One process, two ports**: the public port only serves compatible public APIs and the public page; the admin console, admin API and metrics listen on the admin port only.
- **Configuration is data**: runtime settings live in SQLite and take effect immediately; environment variables are initial defaults only.
- **Single-binary deployment**: one binary or one container, with the admin and public assets embedded at build time.

## Capabilities

**Gateway and protection**

- **Dual-port isolation**: the public entry (default `27100`) serves `/sub`, compatible conversion paths, short links, aggregation subscriptions, the public page, `/version` and `/healthz`; the admin console, `/api/admin/*`, `/metrics` and management paths return 404 / 403 there. The public page, conversion API, short links and aggregation subscriptions can be disabled independently.
- **Compatible APIs**: proxies `/sub`, `/convert`, `/getprofile`, `/getruleset`, `/render`, `/sub2clashr`, `/surge2clash`, `/qx-rewrite` and `/qx-script` with CORS preflight. Browser User-Agents become Clash Verge Rev, empty-node responses are retried up to 3 times, and upstream tokens are injected server-side. Another Subgate can be used as a backend (finite chaining, depth 16).
- **Audit and access control**: records real client IP with geolocation, UA, target, full request URL, selected backend, every attempt, failover and cache state. IP, CIDR, domain, subscription URL, subscription ID and UA blacklists, per-IP and per-subscription-ID rate limits, auto-ban. Node bodies and full responses are never stored.
- **Backend pool and cache**: weighted round-robin, least-latency, sticky routing by subscription or client IP; canary, error-aware retries with a total wait budget, health probes, circuit recovery, manual drain and weight suggestions. Successful results stay in memory with configurable TTL, entry count, body limit and stale-on-total-failure; identical concurrent requests are coalesced.
- **Node masking**: the gateway fetches the real subscription and creates a request-scoped fake subscription in memory; the backend only sees fake nodes and `/__sg/f/<token>`. Responses are restored locally and fake data is destroyed immediately; the task page shows masking details and restore verification.

**Public page, announcements and Markdown**

- **Public page**: a standalone lightweight Vue 3 page with light/dark themes. The converter is a single-column form plus result card that prefers a short link hiding the original URL; advanced settings live in collapsible groups for nodes/naming, connection/subscription and client compatibility. Subscription file names default to brand-date-time generated live (editable under Public Service Settings → Site Brand). The inspector loads lazily, shares the admin analysis components and report, opens centered on desktop and near-fullscreen on mobile (12px margins, fixed header/footer, scrollable body).
- **Announcements**: System → Announcements publishes notices above the public page with important / warning / info / success levels, optional start and end times, dismissal, enable/disable, delete and preview. Up to 20 items, 120-character titles and 4000-character bodies; non-dismissible items require an end time. The public page shows at most three at once with an expand control; dismissal is remembered per content fingerprint, so an edited title, body or level shows again.
- **Safe Markdown**: headings, lists, quotes, code, tables, images and links. Raw HTML is never executed; links are limited to http(s), mailto, root-relative paths and anchors, and always carry `noopener noreferrer nofollow`. The admin editor provides a toolbar, live preview, catalog and word count; phones and touch devices (≤639px or coarse pointer) keep only preview and catalog so tapping a toolbar never focuses an input.
- **Reka UI date/time picker**: announcements use a calendar with hour/minute selects instead of native date inputs. Opening the popover, choosing a date/time and confirming never focuses an editable control.

**Rule center**

- **Rule management**: rules live in `dynamicRules`, each keeping its source, static entries / policy groups, dynamic post-processing profile and publish status. Parse a draft from rule configs or an external URL, edit, validate, preview Clash / FlClash, publish, and optionally add it to rule configs.
- **Public config presets**: only the built-in dynamic rule ships by default. The CM / ACL preset pack lives in `docs/cm-acl-rule-configs.json`; import it via Public Service Settings → Bulk import → Import from URL with the main-branch raw URL, or upload / paste the JSON.
- **Preset rule**: the built-in “CM_Online_Full_CF-based Dynamic Enhancement Rule” (id `subgate-default`, static base from CM_Online_Full_CF / ACL4SSR Online Full CF with gateway-side dynamic enhancements) can be edited, published and deleted. After deletion, Restore preset rule rebuilds it from the template when missing, or resets it and re-adds it to the rule configs when present; older stored names migrate without overwriting custom names.
- **Proxy group orchestration**: static groups can be deleted directly; referencing rules can fall back to the group's first member, switch to DIRECT, or be deleted (FINAL / MATCH is always kept), and member references in other selectors are cleaned. Dynamic capabilities can also remove groups from Clash / Mihomo output by name or `*` wildcard while leaving the static content unchanged.
- **Rule inspection**: no internal/external switch. Pick a library rule, a public rule config, an external URL, or upload / paste content (≤1 MB) to get capability profiles, Mainland China routing, regional routing, target roles, policy groups and searchable details. The admin console and public page share the same components.

**GitHub star verification and privacy**

- **Mandatory domain-preserving masking by default**: overview top subscription IDs, subscription stats (`subId` / `key` / `subUrls`), request logs (`subIds`, `matchedRuleValue` and live SSE), short links, aggregation sources and `url` / `sub_id` blacklist rules (including config exports) keep schemes and domains visible while masking subscription IDs, sensitive path segments and query values (full URLs stay encrypted at rest with `db.key` + AES-256-GCM).
- **Star required to disable masking**: the toggle lives under System → Security & Maintenance → GitHub Star (with quick access in Version Info) and defaults to ON. Disabling it to view full URLs requires GitHub Star verification (enforced with HTTP `403` on the backend; revoking or clearing verification automatically restores masking).
- **Zero-scope Device Flow & persistence**: repository and OAuth App ship built into the project, and verification state + encrypted token persist in SQLite `star_sessions` (1 year) with non-blocking singleflight daily rechecks distinguishing `401` from `403`/`429` rate limits.
- **Always-on footer safety notice**: regardless of Star status, the public converter footer always provides a permanent "Safety & Usage Notice" entry that opens a dialog warning users that subscriptions may be logged or exposed and advising them to use only trusted or self-hosted services.
- **Release notes & redacted issue reporting**: the Version Info dialog shows GHCR update checks, GitHub release note summaries, and a one-click redacted GitHub Issue link containing no subscription URLs, domains, tokens or credentials.

**Operations**

- **Dynamic region groups**: only countries that actually have nodes get groups, using the ISO 3166-1 lexicon (250 entries); empty template groups and their selector references are pruned. The auto-select group is built from dynamic groups only, with a fallback group only for unmatched nodes; server-IP geolocation enrichment, name/geo conflict policy and region priority are supported.
- **Network settings and egress safety**: system proxy / direct / proxy modes with http, https, socks5, socks5h, credentials and a bypass list. A shared safe egress client rejects loopback, private, link-local and cloud-metadata targets and validates every redirect hop.
- **Subscription aggregation**: manage sources and profiles, filter nodes by include/exclude keywords, generate common region groups plus Select / URL-test groups, and publish a private `/agg/<token>` subscription only the maintainer can see. Optional auto-rename rewrites node names as region + index + trait keywords (home broadband, dedicated line, high speed and similar are extracted from the original name while provider names and multipliers are dropped). Output filenames keep the profile name when it can be ASCII-encoded and otherwise fall back to the same default naming as the public page.
- **Managed converters (Docker only)**: connects to the local Docker socket, ships the community subconverter image, and supports blue-green updates and rollback, automatic update checks, logs, and per-instance network, static IP, mounts, ports, DNS, Hosts, environment variables and restart policy.
- **Observability and maintenance**: request trends, subscription insights, admin audit, config import/export, storage cleanup, Prometheus `/metrics` (admin port, authenticated), webhook alerts and GHCR version checks.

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

## Quick start

Docker Compose v2 is required. Source development additionally needs Bun ≥1.3.14 and Rust stable (edition 2024).

### Docker Compose (recommended)

```bash
docker compose up -d
```

After startup:

- Public page: `http://<host>:27100/`
- Conversion: `http://<host>:27100/sub?target=clash&url=...`
- Admin console: `http://127.0.0.1:27101/admin/` (loopback by default; prefer SSH port forwarding)
- Without `ADMIN_PASSWORD`, a fixed initial admin credential is used; change it under Security → Admin Password immediately after the first login.
- The backend pool starts empty: install a managed converter or add an external subconverter / Subgate backend.

`docker-compose.yml` mounts the Docker socket read-write, which is host-root-equivalent control; use it only in trusted environments, remove the mount when not needed, or use the restricted `docker-socket-proxy` overlay in `docker-compose.managed.yml`. See [docs/DEPLOY.md](docs/DEPLOY.md) for deployment and security boundaries.

### Source development

```bash
bun install --frozen-lockfile
bun run dev      # dev admin credential: pw
```

Public page: `http://127.0.0.1:27100/`; admin console: `http://127.0.0.1:27101/admin/`. Edits under `src/web/**` and `src/public/**` hot-reload; `server/**` rebuilds and restarts the backend. Set `ADMIN_PASSWORD` before sharing the LAN, or `ADMIN_HOST=127.0.0.1` for loopback only. Full setup, commands and gates: [docs/development.md](docs/development.md).

> Initial admin credential: `password` (used when `ADMIN_PASSWORD` is unset; change it immediately after the first login).

## Images and architectures

`ghcr.io/geekmus/subgate` is a buildx multi-arch manifest; `docker pull` selects the host platform:

| Platform | Typical devices | Build |
| --- | --- | --- |
| `linux/amd64` | x86_64 servers / NAS / cloud | Native runner |
| `linux/arm64` | ARM64 servers / Raspberry Pi 4/5 | Native runner |
| `linux/386` | 32-bit x86 | `Dockerfile.cross`, musl cross-compile |
| `linux/arm/v7` | 32-bit ARM (Raspberry Pi 2/3 etc.) | `Dockerfile.cross`, musl cross-compile |

No QEMU is used. Images are currently published to GHCR only; for other architectures, open a [GitHub Issue](https://github.com/geekMus/subgate/issues).

## Browser support

Both surfaces target `es2022`:

| Browser | Minimum |
| --- | --- |
| Chrome / Edge | 94 |
| Firefox | 93 |
| Safari | 15.4 |

Internet Explorer is not supported.

## Documentation

**Usage and deployment**

| Document | Contents |
| --- | --- |
| [docs/GUIDE.md](docs/GUIDE.md) | Features, environment variables, routing and cache, console pages, announcements and Markdown, rule center, admin API, metrics, storage and converter hosting |
| [docs/RULE_ENGINE.md](docs/RULE_ENGINE.md) | Rule orchestration and engine: community formats, static group removal, dynamic group filtering and design boundaries (Chinese) |
| [docs/STAR_GATE.md](docs/STAR_GATE.md) | GitHub star verification: device flow, settings, data boundaries and gate integration (Chinese) |
| [docs/DEPLOY.md](docs/DEPLOY.md) | Production deployment: Compose, `docker run`, DPanel / Portainer, image defaults, upgrades and security boundaries |
| [docs/operations.md](docs/operations.md) | Image releases, date versioning, container updates, converter operations, branch rules and GitHub Actions |

**Development and collaboration**

| Document | Contents |
| --- | --- |
| [docs/development.md](docs/development.md) | Environment, startup, commands and gates, layout, implementation points, change map and releases |
| [AGENTS.md](AGENTS.md) | Branch/commit rules, UI acceptance baseline, GitHub Actions and release rules |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Contribution flow, pre-submit checks and PR requirements |
| [SECURITY.md](SECURITY.md) | Security boundaries, vulnerability reporting and scope |

All documents are indexed in [docs/README.md](docs/README.md).

## Contributing and security

- Work on `dev` and merge through a Pull Request to `main`; run `bun run check`, `bun run check:rust` and `bun run test` before submitting.
- Use the [issue templates](.github/ISSUE_TEMPLATE) for bugs and ideas; report security issues privately per [SECURITY.md](SECURITY.md).
- Never commit passwords, tokens, cookies, real subscription links, production data or personal information.

## Disclaimer

This project is an independently designed implementation of a subscription conversion protection gateway and ops console. It is not a derivative of any existing panel, gateway or frontend template. References to subconverter describe the compatible protocol and engine images only; there is no affiliation or endorsement with the [tindy2013/subconverter](https://github.com/tindy2013/subconverter) authors or community image maintainers.

- **Compliance**: follow applicable laws and regulations; illegal use is prohibited.
- **At your own risk**: the authors are not liable for account bans, service interruptions, data loss or other damage.
- **Security boundary**: the admin console, database and Docker socket carry sensitive permissions; use trusted environments and follow [SECURITY.md](SECURITY.md) and [docs/DEPLOY.md](docs/DEPLOY.md).

## Versioning and license

- Versions use dates: releases are `YYYY.MM.DD`, incrementing `.1`, `.2` on the same day; development builds are `YYYY.MM.DD+dev`. The UI, `/api/admin/me` and `/version` share one value.
- Merging into `main` with image-affecting changes makes [publish-image.yml](.github/workflows/publish-image.yml) run checks and tests, then publish the four-architecture image; PRs run [build-image.yml](.github/workflows/build-image.yml) with the same matrix without pushing.
- Licensed under [MIT](LICENSE); third-party and `subconverter` attribution is listed in [NOTICE](NOTICE).
