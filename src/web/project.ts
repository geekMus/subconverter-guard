/*!
 * Subgate · Copyright (c) geekMus
 * Source: https://github.com/geekMus/subgate
 */

import figlet from "figlet";
import ansiShadowFont from "figlet/fonts/ANSI Shadow";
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
let lastBannerVersion = "";
let bannerFontReady = false;
let lastAttributionOptions: ProjectAttributionOptions = {};

const CONSOLE_FONT_MONO = "ui-monospace,SFMono-Regular,Menlo,Monaco,Consolas,monospace";
const ANSI_SHADOW_FONT = "ANSI Shadow";
const ATTRIBUTION_TOKEN = "__SUBGATE_ATTRIBUTION__";

function renderProjectBanner(): string[] {
  try {
    if (!bannerFontReady) {
      figlet.defaults({ fetchFontIfMissing: false });
      figlet.parseFont(ANSI_SHADOW_FONT, ansiShadowFont);
      bannerFontReady = true;
    }
    const art = figlet.textSync(PROJECT.title.toUpperCase(), { font: ANSI_SHADOW_FONT });
    const lines = art.split(/\r?\n/).map((line) => line.replace(/\s+$/, ""));
    while (lines.length > 0 && lines[lines.length - 1] === "") lines.pop();
    if (lines.length > 0) return lines;
  } catch {
    // 字体渲染异常时退回单行标题，保证控制台项目信息仍然可读。
  }
  return [`  ${PROJECT.title.toUpperCase()}`];
}

function mixHexColor(
  from: readonly [number, number, number],
  to: readonly [number, number, number],
  progress: number,
): string {
  const channel = (index: 0 | 1 | 2) =>
    Math.round(from[index] + (to[index] - from[index]) * progress)
      .toString(16)
      .padStart(2, "0");
  return `#${channel(0)}${channel(1)}${channel(2)}`;
}

function logProjectBanner(): void {
  const lines = renderProjectBanner();
  const message = lines.map((line) => `%c${line}`).join("\n");
  const styles = lines.map((_, index) => {
    const progress = lines.length <= 1 ? 0 : index / (lines.length - 1);
    const color = mixHexColor([37, 99, 235], [20, 184, 166], progress);
    return `color:${color};font-family:${CONSOLE_FONT_MONO};font-size:12px;font-weight:700;line-height:1.08;white-space:pre;`;
  });
  console.log(message, ...styles);
}

function logProjectAttribution(
  versionLabel: string,
  copyright: string,
  description: string,
): void {
  const badgeStyle =
    "background:#2563eb;color:#ffffff;font-weight:600;padding:2px 7px;border-radius:4px;";
  const versionStyle = `font-family:${CONSOLE_FONT_MONO};font-size:11.5px;font-weight:600;`;
  const mutedStyle = "font-size:11.5px;opacity:0.65;";
  const descriptionStyle = "font-size:12px;line-height:1.55;";
  const labelStyle = "font-size:11.5px;opacity:0.65;";
  const linkStyle = "color:#3b82f6;font-size:11.5px;text-decoration:underline;";
  const hintStyle = "font-size:11px;opacity:0.6;";
  const codeStyle = `font-family:${CONSOLE_FONT_MONO};font-size:11px;font-weight:500;color:#3b82f6;background:rgba(59,130,246,0.14);padding:1px 5px;border-radius:4px;`;

  console.log(
    `%c${PROJECT.title}%c ${versionLabel}%c · ${copyright}`,
    badgeStyle,
    versionStyle,
    mutedStyle,
  );
  console.log(`%c${description}`, descriptionStyle);
  console.log(
    `%c${t("源码仓库")}%c ${PROJECT.repository}%c · %c${t("文档")}%c ${PROJECT.docs}`,
    labelStyle,
    linkStyle,
    mutedStyle,
    labelStyle,
    linkStyle,
  );
  const hint = t("控制台输入 __SUBGATE_ATTRIBUTION__ 查看结构化项目信息。");
  const tokenAt = hint.indexOf(ATTRIBUTION_TOKEN);
  if (tokenAt >= 0) {
    const prefix = hint.slice(0, tokenAt);
    const suffix = hint.slice(tokenAt + ATTRIBUTION_TOKEN.length);
    console.log(
      `%c${t("问题反馈")}%c ${PROJECT.issues}%c · %c${prefix}%c${ATTRIBUTION_TOKEN}%c${suffix}`,
      labelStyle,
      linkStyle,
      mutedStyle,
      hintStyle,
      codeStyle,
      hintStyle,
    );
  } else {
    console.log(
      `%c${t("问题反馈")}%c ${PROJECT.issues}%c · %c${hint}`,
      labelStyle,
      linkStyle,
      mutedStyle,
      hintStyle,
    );
  }
}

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
    if (lastBannerVersion !== version) {
      lastBannerVersion = version;
      logProjectBanner();
    }
    logProjectAttribution(formatVersionLabel(version), copyright, description);
  }
}

watch(locale, () => {
  if (!lastInstalledVersion) return;
  lastAttributionKey = "";
  installProjectAttribution(lastInstalledVersion, lastAttributionOptions);
});
