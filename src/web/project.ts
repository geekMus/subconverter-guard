/*!
 * subconverter-guard · Copyright (c) geekMus
 * Source: https://github.com/geekMus/subconverter-guard
 */

export function copyrightText(year = new Date().getFullYear()): string {
  return `Copyright (c) ${year} geekMus`;
}

export const COPYRIGHT_YEAR = new Date().getFullYear();

export const PROJECT = {
  name: "subconverter-guard",
  title: "Subconverter Guard",
  description: "部署在 subconverter 前面的监控网关，提供请求日志、黑名单和多个后端节点管理。",
  author: "geekMus",
  copyright: copyrightText(),
  repository: "https://github.com/geekMus/subconverter-guard",
  docs: "https://github.com/geekMus/subconverter-guard/blob/main/docs/GUIDE.md",
  releases: "https://github.com/geekMus/subconverter-guard/releases",
  issues: "https://github.com/geekMus/subconverter-guard/issues",
} as const;

export const PROJECT_LINKS = [
  { key: "repo", label: "GitHub 仓库", href: PROJECT.repository },
  { key: "docs", label: "使用文档", href: PROJECT.docs },
  { key: "releases", label: "更新记录", href: PROJECT.releases },
  { key: "issues", label: "问题反馈", href: PROJECT.issues },
] as const;

/** 版本号以数字开头时补 v，与 simple-theme 侧栏胶囊显示一致。 */
export function formatVersionLabel(version: string | null | undefined): string {
  const value = (version ?? "").trim();
  if (!value) return "";
  return /^\d/.test(value) ? `v${value}` : value;
}

export interface ProjectBuildInfo {
  commit?: string;
  branch?: string;
  buildTime?: string;
  release?: boolean;
}

export interface ProjectAttribution {
  name: string;
  title: string;
  description: string;
  author: string;
  copyright: string;
  version: string;
  versionScheme: string;
  release: boolean;
  commit: string;
  branch: string;
  buildTime: string;
  repository: string;
  docs: string;
  releases: string;
  issues: string;
}

declare global {
  interface Window {
    /** 浏览器控制台可查的项目归属信息（只读）。 */
    __SUBCONVERTER_GUARD_ATTRIBUTION__?: ProjectAttribution;
  }
}

let lastAttributionKey = "";

function upsertMeta(name: string, content: string): void {
  let el = document.head.querySelector<HTMLMetaElement>(`meta[name="${name}"]`);
  if (!el) {
    el = document.createElement("meta");
    el.name = name;
    document.head.appendChild(el);
  }
  el.content = content;
}

/**
 * 参考 Simple Theme 的隐形归属信息：不占用界面，只透出到 DOM、window 对象和控制台。
 * 同时更新 meta、JSON-LD、body data-*、#app-version-info 与 window.__SUBCONVERTER_GUARD_ATTRIBUTION__。
 */
export function installProjectAttribution(rawVersion: string, build: ProjectBuildInfo = {}): void {
  const version = (rawVersion || "").trim();
  if (!version) return;
  const copyright = copyrightText();
  const info: ProjectAttribution = {
    ...PROJECT,
    copyright,
    version,
    versionScheme: "date",
    release: build.release ?? !version.endsWith("+dev"),
    commit: (build.commit || "unknown").trim() || "unknown",
    branch: (build.branch || "unknown").trim() || "unknown",
    buildTime: (build.buildTime || "").trim(),
  };
  const attributionKey = `${version}|${info.commit}|${info.buildTime}`;
  if (attributionKey === lastAttributionKey) return;
  lastAttributionKey = attributionKey;

  if (typeof document !== "undefined") {
    upsertMeta("version", version);
    upsertMeta("source", PROJECT.repository);
    upsertMeta("description", PROJECT.description);
    upsertMeta("author", PROJECT.author);
    upsertMeta("copyright", copyright);
    upsertMeta("generator", "Vite");
    if (info.commit) upsertMeta("build-commit", info.commit);
    if (info.buildTime) upsertMeta("build-time", info.buildTime);
    document.body.dataset.app = PROJECT.name;
    document.body.dataset.source = PROJECT.repository;
    document.body.dataset.copyright = copyright;
    document.body.dataset.description = PROJECT.description;
    document.body.dataset.version = version;
    document.body.dataset.commit = info.commit;
    if (info.buildTime) document.body.dataset.buildTime = info.buildTime;
    document.body.dataset.release = String(info.release);

    let versionNode = document.getElementById("app-version-info");
    if (!versionNode) {
      versionNode = document.createElement("script");
      versionNode.id = "app-version-info";
      versionNode.setAttribute("type", "application/json");
      document.head.appendChild(versionNode);
    }
    versionNode.textContent = JSON.stringify(info);

    const ld = document.getElementById("project-jsonld");
    if (ld) {
      ld.textContent = JSON.stringify(
        {
          "@context": "https://schema.org",
          "@type": "SoftwareApplication",
          name: PROJECT.name,
          description: PROJECT.description,
          applicationCategory: "WebApplication",
          codeRepository: PROJECT.repository,
          softwareVersion: version,
          datePublished: info.buildTime || undefined,
          copyrightHolder: { "@type": "Person", name: PROJECT.author },
          author: { "@type": "Person", name: PROJECT.author },
          sameAs: [PROJECT.docs, PROJECT.releases, PROJECT.issues],
        },
        null,
        2,
      );
    }
  }

  if (typeof window !== "undefined") {
    try {
      Object.defineProperty(window, "__SUBCONVERTER_GUARD_ATTRIBUTION__", {
        value: info,
        writable: false,
        configurable: false,
        enumerable: false,
      });
    } catch {
      // 属性已存在时忽略，不影响页面。
    }
  }

  if (typeof console !== "undefined") {
    const badge = "background:#0961e8;color:#fff;font-weight:600;padding:2px 6px;border-radius:4px";
    const plain = "color:#6b7280";
    const label = "color:#9ca3af";
    const value = "color:#0961e8;text-decoration:underline";
    const commitSuffix = info.commit !== "unknown" ? ` (${info.commit})` : "";
    console.log(
      `%c${PROJECT.title}%c ${formatVersionLabel(version)}${commitSuffix} · ${copyright} · ${PROJECT.description}`,
      badge,
      plain,
    );
    console.log(`%c源码仓库%c ${PROJECT.repository} · 文档 ${PROJECT.docs}`, label, value);
    console.log(
      `%c版本信息%c #app-version-info · meta[name=version|build-commit|build-time] · /api/admin/me`,
      label,
      value,
    );
    console.log(
      `%c问题反馈%c ${PROJECT.issues} · 控制台输入 __SUBCONVERTER_GUARD_ATTRIBUTION__ 查看结构化项目信息。`,
      label,
      value,
    );
  }
}
