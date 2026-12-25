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

Tech stack: Rust (Axum + Tokio + rusqlite) + Vue 3 + TypeScript + Vite 7 + Tailwind CSS v4 + Element Plus + Bun ≥1.3.14

UI and API copy is bilingual (Chinese and English, Chinese default); the public page and admin top bar provide a persisted language switch, and the server localizes error and message fields from `Accept-Language`.

[中文](README.md) | **English**

</div>

---

## Features

- **Dual-port isolation**: the public entry (`HOST:PORT`, default `27100`) only serves subconverter-compatible read-only public APIs, a locally generated `/version`, `/healthz`, a public subscription converter page (`/`, fixed to same-site `/sub`), same-site short links (`/d/<code>`) and private operator aggregation subscriptions (`/agg/<token>`, not shown on the public page); the admin console, `/api/admin/*`, and `/metrics` listen only on `127.0.0.1:27101` (configurable) and return 404 / 403 on the public port. Under System → Public Service Settings → More Settings → Public Services the admin can independently enable or disable the public converter page, subscription conversion APIs, short link service and aggregation subscriptions (all four are enabled by default, shown as responsive service cards with custom state switches that display their current status). Disabling any service returns 404 for all of its entrypoints—including existing short links and aggregation subscription links—while retaining data and configuration. Dependencies: the short link service requires the conversion API, and the public short-link creation API also requires the public page; existing /d/* short links do not depend on the public page. The conversion API and aggregation subscriptions are independent. Disabling the conversion API marks the short link service as unavailable, while disabling only the public page makes the public config/creation APIs return 404 and keeps existing short links accessible. The Public Service Settings page uses consistent section cards for Site Brand (icon/name preview, site name, and scope), Remote Configurations (search, batch import/export, add group, default banner, and group configuration workspace), and the collapsed More Settings card with public service switches, short links, and footer/version branding; validation errors in hidden fields expand and scroll to the field automatically. Outbound server-side fetches for node-masked subscriptions, aggregation sources, alert webhooks, and public `url`/`config` forwarding targets enforce SSRF protection (local, private, link-local, and cloud metadata addresses are blocked by default, with DNS resolution filtering and hop-by-hop redirect validation; set `SSRF_ALLOW_PRIVATE_NETWORKS=true` only when private self-hosted subscriptions or webhooks are required, while metadata and link-local targets stay blocked).
- **Public converter and same-site short links**: the public `/` page is a standalone lightweight Vue 3 subscription converter with its own clean Subgate card design (light/dark themes, top toolbar): a top feature switcher separates Subscription Converter and Rule Inspector: the converter tab uses a centered single-column layout stacking the "Subscription Conversion Tool" and "Conversion Result" cards vertically with matching width, with the Reset button on the right side of the Subscription Conversion Tool card header; the lazily loaded Rule Inspector tab shares the same workbench and report components as the admin console and shows reports in a modal (centered dialog on desktop, full-screen on mobile with fixed header/footer and scrollable content), follows the current remote config by default and offers a grouped remote-config select with the Inspect Selected Rule button above it, plus external rule URLs, uploaded rule files and pasted content; all text inputs (including advanced settings) can be drag-resized vertically, while the result card lists the short link first (recommended, hiding the original subscription URL) followed by the subscription link as read-only text blocks that wrap long URLs and cannot be drag-resized; clicking Generate Short Link only generates and shows the short link without exposing the full subscription URL (the subscription link field notes that it is hidden), while Generate Subscription URL shows the full link; advanced settings stay collapsed by default and expand into three grouped sections ("Nodes & Naming", "Connection & Subscription", "Client Compatibility") with each input on its own row and a “?” help button beside every field and toggle that shows a concrete description and example on hover (tap on mobile), showing an adjusted-count badge only when changed, defaulting all advanced switches to off except Clash New Field Names, and default to auto client detection, with output types grouped as Popular clients / Other clients / Node link formats: Auto-detect client appears first under Popular clients with a Recommended tag, and popular clients cover Clash-compatible clients (Mihomo / Clash Verge / Stash), Sing-Box (Hiddify / Karing), Shadowrocket (using `target=mixed` universal subscription), V2Ray (v2rayN / v2rayNG), Surge 5/6, Loon, Quantumult X and Surfboard, while Surge 2/3/4, Quantumult, ClashR, Mellow, Shadowsocks SIP002/SIP008, ShadowsocksD, SSR and Trojan remain available as compatible formats; clients sharing the same target/ver are merged into one entry without duplicates, grouped remote-config presets (seeded from sub-web-modify and managed per group under Public Page in the admin console — including up to 4 custom colored text tags per option such as “Recommended”, shown in the public dropdown and selected value, with a tag color popover offering preset swatches, native custom color and hex input, and an inline shortcut to edit the 1–12 color preset palette — and custom URLs), include/exclude/rename/interval, insert-default-node and client-specific options, and no backend switching (always same-site `/sub`). The footer is pinned to the bottom of the viewport and groups the current service version from `/version` and copyright information together in a centered line when a version provider is configured. Its first primary action creates the recommended `/d/<code>` short link, and it can also generate long links (repeating the same conversion reuses the existing active link and only creates a new one when missing, expired or disabled), and parse `/sub?...` links back into the form. The remote configuration list detects duplicate URLs, duplicate names within a group, and field validation issues in real time, surfacing them in the card header, an issue summary banner, group navigation badges, and inline row warnings, with a shortcut to jump to the first group with issues; validation errors block saving while duplicate warnings do not. Remote configurations also support bulk export and import: the export dialog presents selection status, selected group and item counts, a progress bar, select-all / clear-selection controls and expandable group cards with monogram badges and selection states, square group checkboxes, and whole-row clickable child items that use brightness to indicate selection, then downloads a JSON backup; the import dialog guides users through Choose Source → Preview & Confirm, switching between uploading a JSON file (drag or click, parsed automatically) and pasting JSON content. Its preview uses a two-column layout on desktop and a single column on narrow screens, combining selection statistics, group cards with destination mapping, duplicate handling, default-flag control, and capacity guidance; imported entries are added to the current draft and take effect after saving. The console's Short Links page supports search/filter, create, enable/disable, renew, note/TTL editing, delete and copy; Public Service Settings → More Settings → Public Services independently toggles the public converter page, subscription conversion APIs, short link service and aggregation subscriptions (disabled entrypoints return a 404 page while `/healthz`, `/version` and masking callbacks remain available), and Public Service Settings → More Settings → Short Links configures the default TTL (90 days), sliding renewal, public base URL and creation rate limit. `/d/<code>` reuses the existing guard/cache/log pipeline, and request logs record both the short code and the resolved full conversion link. The public page disables generation buttons based on service availability and shows the reason: when the conversion API is disabled both Generate Subscription URL and Generate Short Link are disabled; when only the short link service is disabled Generate Short Link is disabled with a short-link-disabled notice while Generate Subscription URL remains available; when only the public page is disabled the page itself returns 404 while existing short links stay accessible. The public page also injects read-only hidden project attribution (meta tags, JSON-LD, body data attributes, `#app-version-info`, `window.__SUBGATE_ATTRIBUTION__`, and console notice) without affecting the visible layout.
- **Compatible public APIs with upstream adaptation**: proxies `/sub`, `/convert`, `/getprofile`, `/getruleset`, `/render`, etc. with CORS preflight; browser User-Agents are replaced with the Clash Verge Rev UA, `400 No nodes were found!` responses are retried up to 3 times, and upstream Tokens are injected server-side. Clash-family outputs (including `target=auto` resolved to Clash) repair regional proxy groups using node flag emojis and case-insensitive region tokens: nodes missed by template regexes are added to existing region groups (a lone `DIRECT` placeholder is replaced), and when the configured default remote config is used, missing groups for recognized regions are created and linked from the main selector while existing group order, rules and custom template layouts stay unchanged. Another Subgate instance can be added directly as a backend (its `/version` and `/sub` public endpoints are subconverter-compatible) with finite chaining allowed; the legacy `x-subgate-hop` anti-nesting block has been removed, retaining only cycle-reference detection and a bounded internal forwarding depth (`x-subgate-depth`, up to 16 hops) to prevent infinite recursion. Upstream management paths such as `/readconf` are not exposed in the console and return 403 on the public port.
- **Network settings**: a dedicated System → Network Settings page provides a global proxy switch, proxy URL (http / https / socks5 / socks5h, optional authentication) and optional bypass list (domains / subdomains, IPs, CIDR). When enabled, all external HTTP(S) requests initiated by the project itself (rule inspection and rule parsing source fetches, subscription source and aggregation group fetching, node-masked source fetching, alert webhooks, online IP geolocation queries, version checks, backend probes and remote conversion backend requests, managed converter registry digest lookups, etc.) go through the proxy and the proxy resolves target hostnames; saving rebuilds client connection pools immediately, and when the proxy is unavailable external requests fail without falling back to direct connections. Loopback, private networks, single-label / local hostnames, custom bypass entries, Docker Engine API, managed container health checks and Docker internal communication always connect directly. Config export strips credentials from the proxy URL when sensitive values are excluded.
- **Subgate universal rule & dynamic region groups**: the rule library ships with a regular default rule "Subgate 通用规则" (generated from `ACL4SSR_Online_Full_CF.ini`, initially published and added to the "Subgate 规则" group in public service configs); users can edit, publish or delete it like any other rule, and once deleted it stays deleted. On upgrade, existing installations convert the legacy built-in public-config entry into this default rule once while preserving its group, label, default flag and order. Rules and public configs are served through the public read-only route `/__sg/rules/<id>.ini` (with ETag / 304; the legacy static built-in route remains for compatibility). For Clash / Mihomo responses the gateway creates region groups only for countries that actually have nodes in the current subscription (e.g. Germany, Türkiye, India) using a unified ISO 3166-1 lexicon (250 entries with flags, Chinese/English names and city/airport aliases), with no preset fixed country groups; empty region groups left by the template or upstream and every selector reference to them are pruned, the auto-select group is rebuilt from dynamic region groups only, selector policies are applied, a `🌐 其他节点` fallback group is added only when unmatched nodes exist, and rules, non-region groups and dynamic filter groups are preserved with idempotent rewrites. Nodes without a usable name signal can use server-IP geolocation enrichment (DNS and result caches, concurrency and timeout budgets, CDN/Anycast and mixed-country answers ignored, name-first or geo-first conflict policy); responses are cached with a policy fingerprint and the latest 24 aggregate diagnostic records are kept in memory without node names or server addresses. The "Conversion → Rule Management" menu is the single place to manage rules: the library ships with the default "Subgate 通用规则" rule (editable, publishable and deletable; deleting it also removes its public-config entry and it is never recreated). Rules are no longer split into built-in vs external categories and there is no separate built-in policy menu; rules are persisted in settings `dynamicRules`, each storing its source, static entries / policy-group `spec`, its own dynamic post-processing `profile` and publish status; rule names allow up to 200 characters and public config names support up to 200 characters as well. A new rule can be parsed from public service config rule sources or an external rule URL (remote fetches follow the secure outbound policy (8s per attempt, one automatic retry, 2 MB limit; when the global proxy is enabled under Network Settings, rule-source fetches go through the configured proxy and the proxy resolves target hostnames)), then edited (entries, order, enablement, targets, match values, dynamic region groups, selector policies, extra rules), validated in real time (types, domains, keywords, CIDR, IP, regions, ports, regex, target references, fallbacks and dynamic policy) and previewed as a Clash / FlClash import (policy groups, enabled rule order, route tests and dynamically rendered INI). Publishing stores the rule under a new name in `dynamicRules` and optionally adds it to public service configs (default group "Subgate 规则", or an existing/custom group); public entries use `dynamicRuleId`, get a server-generated URL with a "规则" badge, cannot be re-pointed or added via import, and published rules are rendered on demand at `/__sg/rules/<id>.ini` (ETag / 304); during conversion the gateway recognizes the rule URL, rewrites upstream `config` to a fetchable URL and applies the rule's own dynamic region groups, selectors and extra rules. **Rule Inspector** lives under "Conversion → Rule Inspector" and has no internal/external mode switch: choose any rule from the library (default rule, drafts and published rules) or from public service configs, enter an external rule URL fetched securely by the server, or import a rule file / paste content (INI, Clash YAML or line rules, up to 1 MB). Feature profiles (ad blocking & reject, video & streaming, AI, instant messaging, Microsoft / Apple / Google, gaming, music, download acceleration, LAN, CDN, Mainland China routing, overseas proxy, dynamic extra rules, with evidence), Mainland China routing mode with direct/proxy evidence, regional routing (actively routed / selector selectable / group only with targets and selectors), target roles and traffic distribution, policy groups and searchable rule details are all derived from the actual analyzed content instead of hard-coded conclusions. The same inspection workbench, report and report modal are shared by the admin console and the public page; the public page switches to Rule Inspector from the top feature switcher and lets users inspect published rules and static rules from public service configs (following the current remote config by default or picked from a remote-config select) as well as external rule URLs, uploaded rule files, and pasted content (`GET /api/public/rules/inspect/sources`, `POST /api/public/rules/inspect`; drafts and non-public rules stay hidden; gated by the public page switch). The legacy global rule post-processing profile (`rulePostprocess`) and built-in route remain for backward compatibility and as the default template for new rules.
- **Request audit & subscription recognition**: records real client IP with geolocation, User-Agent, `target`, complete request URL, actual backend, every attempt, failover and cache status in real time; subscription URL, domain and ID are extracted together with the parsed node count and traffic/expiry metadata from recognizable subscription responses, without storing node details, full response bodies or subscription snapshots; the Subscription Insights page aggregates requests, node counts, traffic usage, expiry and trends per subscription with status filters and sorting. Supports filters, detail dialogs and 24-hour / 7-day trends; the log database keeps a partial index for subscription queries so large log volumes stay fast on subscription insights and top-item aggregations.
- **Access control**: IP, CIDR, domain, subscription URL, subscription ID and User-Agent blacklist rules (permanent / temporary, auto-ban), plus per-IP and per-subscription-ID rate limits; trusted reverse proxies are configurable and default to `127.0.0.1,::1` only.
- **Multi-backend pool & failover**: weighted round-robin, least-latency, or sticky routing by subscription ID / URL / client IP; canary trials, error-aware retries with a total wait budget, health probing, automatic pause after consecutive failures with probe recovery, manual drain and weight suggestions. Backend request building, token injection, probe contracts, and empty-node retry detection are abstracted behind a backend adapter (the built-in `subconverter` adapter is the current default, with an `adapter` field reserved in the database and API) to support additional backend kinds later.
- **In-memory result cache**: caches successful conversions only in memory with configurable TTL, max entries, max body size and “serve stale cache when all backends fail”; identical concurrent requests are coalesced, with `x-subgate-cache` and `x-subgate-attempts` response headers.
- **Node masking mode (backend isolation)**: when enabled with a backend-reachable public base URL, cache-miss requests to `/sub` and `/d/<code>` are fetched by the gateway, nodes are replaced with shape-valid fake values in a request-scoped in-memory fake subscription, and the backend only pulls `/__sg/f/<token>` containing fake nodes and fake URLs. Responses are restored locally by target format (Clash YAML, JSON, Surge/QuanX INI, Base64 links, template and MANAGED-CONFIG URL echoes) and fake data is destroyed immediately; unsupported formats/protocols and residual fake values fail closed with 502. The admin Node Masking page polls an in-memory live view of active/recent stages, durations and failures without adding database writes; task details open in a modal with a Git-style diff (red fake values seen by the backend vs green locally restored masked previews; full values are never shown) and restore verification, including category, first-character hint, length, occurrences and restore counts. The isolation model and limitations are documented in [docs/development.md](docs/development.md) instead of being shown in the UI.
- **Subscription aggregation (private distribution)**: the admin console adds Sources and Aggregation Profiles under the Subscriptions group for single-operator use: add airport subscriptions (per-source User-Agent, notes, enable/disable, automatic fetch and parsing of Clash YAML / Sing-box / Base64 node lists and other common formats, recording node count, traffic and expiry; auto-refresh every 360 minutes (6 hours) by default with a configurable default interval in the Sources page header and per-source custom intervals in minutes (minimum 1 minute), plus manual single/all refresh with captured errors); combine multiple sources into aggregation profiles with include/exclude keyword filters on node names (informational nodes such as remaining traffic/expiry notices are skipped automatically and duplicate names get numeric suffixes), optional automatic Clash proxy groups for Hong Kong / Taiwan / Japan / Singapore / US / Korea / UK / Germany alongside Select and URL-test groups, and a private subscription link `/agg/<token>` served on the public listener (GET/HEAD only, Clash/Mihomo YAML output; copy path or reset token in the console; disabled or unknown tokens, or disabling More Settings → Public Services → Aggregation Subscriptions, return 404). The public page and `/api/public/config` expose no aggregation links or subscription information; aggregation remains a private operator-only forwarding capability.
- **Built-in converter hosting (Docker only)**: auto-connects to the local Docker socket and bundles the community-enhanced `asdlokj1qpi23/subconverter` image (v0.9.9 series with Sing-box / Clash Meta and newer protocols such as anytls, mieru, hysteria2 and tuic; custom tags and registry prefixes like `docker.1ms.run/` are allowed, e.g. `docker.1ms.run/asdlokj1qpi23/subconverter:latest`); the instance name is used verbatim as the container name and managed backend name, with blue-green updates and rollback, auto-update checks, logs, and per-instance network, static IP, mounts, ports, DNS, Hosts, environment variables and restart policy.
- **Alerts & operations**: a dedicated Alert Notifications page for a generic Webhook (circuit open/recovery, full pool outage) with test alerts; config import/export, admin audit log, storage usage and selective cleanup, Prometheus `/metrics` (admin port and login required) and GHCR version check.
- **Admin console**: Vue 3 + TypeScript + Tailwind CSS v4 + Element Plus flat console; light / dark / system themes, mobile adaptation, accessible forms, field-level validation, custom site name and icon, version dialog and build-time embedded static assets.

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

| Subscriptions | Backend Pool |
| --- | --- |
| ![Subscriptions](docs/screenshots/zh/desktop/subscriptions.png) | ![Backends](docs/screenshots/zh/desktop/backends.png) |

| Protection & Logs | Alert Notifications |
| --- | --- |
| ![Settings](docs/screenshots/zh/desktop/settings.png) | ![Notifications](docs/screenshots/zh/desktop/notifications.png) |

| System | Blacklist |
| --- | --- |
| ![System](docs/screenshots/zh/desktop/system.png) | ![Blacklist](docs/screenshots/zh/desktop/blacklist.png) |

| Login | Managed Converters |
| --- | --- |
| ![Login](docs/screenshots/zh/desktop/login.png) | ![Converters](docs/screenshots/zh/desktop/converters.png) |

| Public Service Settings · Light | Public Service Settings · Dark |
| --- | --- |
| ![Public Service Settings · Light](docs/screenshots/zh/desktop/public-page-light.png) | ![Public Service Settings · Dark](docs/screenshots/zh/desktop/public-page-dark.png) |

### Mobile

> Captured at a 390×844 viewport (2x), covering the public converter page, main console pages and login.

| Public portal · Light | Public portal · Dark |
| --- | --- |
| ![Mobile portal · Light](docs/screenshots/zh/mobile/portal-light.png) | ![Mobile portal · Dark](docs/screenshots/zh/mobile/portal-dark.png) |

| Overview | Request logs | Subscriptions |
| --- | --- | --- |
| ![Mobile overview](docs/screenshots/zh/mobile/overview.png) | ![Mobile request logs](docs/screenshots/zh/mobile/logs.png) | ![Mobile subscriptions](docs/screenshots/zh/mobile/subscriptions.png) |

| Backend Pool | Protection & Logs | Login |
| --- | --- | --- |
| ![Mobile backends](docs/screenshots/zh/mobile/backends.png) | ![Mobile settings](docs/screenshots/zh/mobile/settings.png) | ![Mobile login](docs/screenshots/zh/mobile/login.png) |

| Mobile Public Service Settings · Light | Mobile Public Service Settings · Dark |
| --- | --- |
| ![Mobile Public Service Settings · Light](docs/screenshots/zh/mobile/public-page-light.png) | ![Mobile Public Service Settings · Dark](docs/screenshots/zh/mobile/public-page-dark.png) |

---

## Quick Start

Requirements: Docker Compose v2 (production, `linux/arm64` image only); source development additionally needs Bun ≥1.3.14 and Rust stable (edition 2024). If you need support for other operating systems/platforms or CPU architectures (for example `linux/amd64` or `linux/arm/v7`), please open a [GitHub Issue](https://github.com/geekMus/subgate/issues) to let us know.

### Docker Compose (recommended)

```bash
docker compose up -d

# Without ADMIN_PASSWORD, the default admin password is `password`; change it after first login
```

After startup:

- Public subscription converter page: `http://<host>:27100/` (fixed to same-site `/sub`, with same-site `/d/<code>` short links)
- Subscription conversion entry: `http://<host>:27100/sub?target=clash&url=...`
- Admin console: `http://127.0.0.1:27101/admin/` (loopback only by default; use `ssh -L 27101:127.0.0.1:27101 user@server` for remote access)
- Admin password: without `ADMIN_PASSWORD` the default admin password is `password`; change it under Security & Maintenance → Admin password after first login (startup logs and the console keep reminding you).
- The backend list is empty on first startup: install a hosted converter on the Managed Converters page, or add an external subconverter / Subgate backend on the Backend Pool page.

`docker-compose.yml` mounts the host Docker socket read-write (`rw`) by default (`/var/run/docker.sock`), auto-detects it and the container network on startup. Mounting the Docker socket grants root-equivalent control and should only be used in trusted environments; remove that mount when hosted converters are not needed, or switch to the restricted `docker-socket-proxy` overlay (`docker-compose.managed.yml`) to reduce privileges. See [docs/DEPLOY.md](docs/DEPLOY.md) (Chinese) for `docker run`, DPanel deployment, image defaults, password reset and upgrades.

### Source development

```bash
bun install --frozen-lockfile
bun run dev      # starts Vite and the Rust backend; default admin password in dev mode is pw
```

After startup both local and LAN access work: public page `http://127.0.0.1:27100/` or `http://<LAN-IP>:27100/`, admin console `http://127.0.0.1:27101/admin/` or `http://<LAN-IP>:27101/admin/` (the admin port redirects to the Vite dev server on the host used in the request, and the public page is reverse-proxied from port 27100 to the public Vite dev server for hot reload). Edits under `src/web/**` or `src/public/**` update the pages live, and edits to backend sources such as `server/**` rebuild and restart the Rust backend automatically, without manual rebuilding or restarting the dev process. The dev default admin password is `pw`; set `ADMIN_PASSWORD` before using it on a shared LAN, or set `ADMIN_HOST=127.0.0.1` to allow loopback access only.

See [docs/development.md](docs/development.md) (Chinese) for the full development environment, commands and gates.

---

## Browser Support

The admin console and public converter page are built with Vite targeting `es2022`:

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

Subgate is an independently designed and implemented subscription conversion protection gateway and ops console. It is not derived from any existing management panel, subscription conversion gateway or frontend template. References to subconverter describe the compatible converter protocol and engine image only; this project is not affiliated with or endorsed by the authors of [tindy2013/subconverter](https://github.com/tindy2013/subconverter) or maintainers of community variants such as asdlokj1qpi23/subconverter.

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