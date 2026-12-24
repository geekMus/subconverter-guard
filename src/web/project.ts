/*!
 * Subgate · Copyright (c) geekMus
 * Source: https://github.com/geekMus/subgate
 */

import { locale, t } from "@shared/i18n";
import { watch } from "vue";

export function copyrightText(year = new Date().getFullYear()): string {
  return `Copyright (c) ${year} geekMus`;
}

export const PROJECT = {
  name: "subgate",
  title: "Subgate",
  get description() {
    return t("Subgate 是一个独立设计实现的订阅转换防护网关与运维控制台。");
  },
  author: "geekMus",
  license: "MIT",
  repository: "https://github.com/geekMus/subgate",
  docs: "https://github.com/geekMus/subgate/blob/main/docs/GUIDE.md",
  releases: "https://github.com/geekMus/subgate/releases",
  issues: "https://github.com/geekMus/subgate/issues",
} as const;

/** 版本号以数字开头时补 v，与侧栏胶囊显示一致。 */
export function formatVersionLabel(version: string | null | undefined): string {
  const value = (version ?? "").trim();
  if (!value) return "";
  return /^\d/.test(value) ? `v${value}` : value;
}

export interface ProjectAttribution {
  name: string;
  title: string;
  description: string;
  author: string;
  license: string;
  copyright: string;
  version: string;
  versionScheme: "date";
  release: boolean;
  repository: string;
  docs: string;
  releases: string;
  issues: string;
}

export interface ProjectAttributionOptions {
  /** 页面自身的 description meta；传函数可按当前语言动态解析，缺省与项目描述一致。 */
  metaDescription?: string | (() => string);
}

declare global {
  interface Window {
    /** 浏览器控制台可查的项目归属信息（只读）。 */
    __SUBGATE_ATTRIBUTION__?: ProjectAttribution;
    /** 兼容旧项目名的归属信息入口。 */
    __SUBCONVERTER_GUARD_ATTRIBUTION__?: ProjectAttribution;
  }
}

let lastAttributionKey = "";
let lastInstalledVersion = "";
let lastAttributionOptions: ProjectAttributionOptions = {};

function resolveMetaDescription(options: ProjectAttributionOptions): string {
  const raw =
    typeof options.metaDescription === "function"
      ? options.metaDescription()
      : options.metaDescription;
  const trimmed = (raw ?? "").trim();
  return trimmed || PROJECT.description;
}

function upsertMeta(name: string, content: string): void {
  let el = document.head.querySelector<HTMLMetaElement>(`meta[name="${name}"]`);
  if (!el) {
    el = document.createElement("meta");
    el.name = name;
    document.head.appendChild(el);
  }
  el.content = content;
}

function upsertJsonScript(id: string, type: string, value: unknown, pretty = false): void {
  let el = document.getElementById(id);
  if (!el) {
    el = document.createElement("script");
    el.id = id;
    el.setAttribute("type", type);
    document.head.appendChild(el);
  }
  el.textContent = pretty ? JSON.stringify(value, null, 2) : JSON.stringify(value);
}

/**
 * 参考 Simple Theme 的隐形归属信息：不占用界面，只透出到 DOM、window 对象与控制台。
 * 同时更新 meta、JSON-LD、body data-*、#app-version-info 与只读 window 归属对象。
 */
export function installProjectAttribution(
  rawVersion: string,
  options: ProjectAttributionOptions = {},
): void {
  const version = (rawVersion || "").trim();
  if (!version) return;
  lastInstalledVersion = version;
  lastAttributionOptions = options;
  const copyright = copyrightText();
  const description = PROJECT.description;
  const metaDescription = resolveMetaDescription(options);
  const info: ProjectAttribution = {
    ...PROJECT,
    description,
    copyright,
    version,
    versionScheme: "date",
    release: !version.endsWith("+dev"),
  };
  const attributionKey = `${version}|${copyright}|${locale.value}|${metaDescription}`;
  if (attributionKey === lastAttributionKey) return;
  lastAttributionKey = attributionKey;

  if (typeof document !== "undefined") {
    upsertMeta("application-name", PROJECT.name);
    upsertMeta("version", version);
    upsertMeta("source", PROJECT.repository);
    upsertMeta("description", metaDescription);
    upsertMeta("author", PROJECT.author);
    upsertMeta("license", PROJECT.license);
    upsertMeta("copyright", copyright);
    upsertMeta("generator", "Vite");
    document.body.dataset.app = PROJECT.name;
    document.body.dataset.source = PROJECT.repository;
    document.body.dataset.copyright = copyright;
    document.body.dataset.author = PROJECT.author;
    document.body.dataset.description = description;
    document.body.dataset.version = version;
    document.body.dataset.release = String(info.release);

    upsertJsonScript("app-version-info", "application/json", info);
    upsertJsonScript(
      "project-jsonld",
      "application/ld+json",
      {
        "@context": "https://schema.org",
        "@type": "SoftwareApplication",
        name: PROJECT.name,
        description,
        applicationCategory: "WebApplication",
        codeRepository: PROJECT.repository,
        softwareVersion: version,
        license: "https://opensource.org/licenses/MIT",
        copyrightHolder: { "@type": "Person", name: PROJECT.author },
        author: { "@type": "Person", name: PROJECT.author },
        sameAs: [PROJECT.docs, PROJECT.releases, PROJECT.issues],
      },
      true,
    );
  }

  if (typeof window !== "undefined") {
    const frozen = Object.freeze(info);
    for (const property of ["__SUBGATE_ATTRIBUTION__", "__SUBCONVERTER_GUARD_ATTRIBUTION__"] as const) {
      try {
        Object.defineProperty(window, property, {
          value: frozen,
          writable: false,
          configurable: false,
          enumerable: false,
        });
      } catch {
        // 属性已存在时忽略，不影响页面。
      }
    }
  }

  if (typeof console !== "undefined") {
    const badge = "background:#0961e8;color:#fff;font-weight:600;padding:2px 6px;border-radius:4px";
    const plain = "color:#6b7280";
    const label = "color:#9ca3af";
    const value = "color:#0961e8;text-decoration:underline";
    console.log(
      `%c${PROJECT.title}%c ${formatVersionLabel(version)} · ${copyright} · ${description}`,
      badge,
      plain,
    );
    console.log(`%c${t("源码仓库")}%c ${PROJECT.repository} · ${t("文档")} ${PROJECT.docs}`, label, value);
    console.log(
      `%c${t("问题反馈")}%c ${PROJECT.issues} · ${t("控制台输入 __SUBGATE_ATTRIBUTION__ 查看结构化项目信息。")}`,
      label,
      value,
    );
  }
}

watch(locale, () => {
  if (!lastInstalledVersion) return;
  lastAttributionKey = "";
  installProjectAttribution(lastInstalledVersion, lastAttributionOptions);
});
