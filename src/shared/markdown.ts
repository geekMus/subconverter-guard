import MarkdownIt from "markdown-it";
import type { Token } from "markdown-it";

/**
 * 公告 Markdown 渲染：公开页、后台预览与摘要共用同一份实现。
 *
 * 安全策略：关闭原始 HTML（html: false），链接与图片默认带
 * rel="noopener noreferrer nofollow"，并拒绝 javascript: / data: 等协议。
 */
const md = new MarkdownIt({
  html: false,
  linkify: true,
  breaks: true,
  typographer: false,
});

md.validateLink = (url: string): boolean => {
  const value = url.replace(/[\u0000-\u001f\u007f\s]+/g, "");
  if (!value || value.startsWith("//")) return false;
  return /^(?:https?:|mailto:|\/|#)/i.test(value);
};

type RendererRule = NonNullable<(typeof md.renderer.rules)["link_open"]>;

const renderToken: RendererRule = (tokens, idx, options, _env, self) =>
  self.renderToken(tokens, idx, options);

const linkOpen: RendererRule = md.renderer.rules.link_open ?? renderToken;
md.renderer.rules.link_open = (tokens, idx, options, env, self) => {
  const token = tokens[idx];
  if (token) {
    token.attrSet("target", "_blank");
    token.attrSet("rel", "noopener noreferrer nofollow");
  }
  return linkOpen(tokens, idx, options, env, self);
};

const image: RendererRule = md.renderer.rules.image ?? renderToken;
md.renderer.rules.image = (tokens, idx, options, env, self) => {
  const token = tokens[idx];
  if (token) {
    token.attrSet("loading", "lazy");
    token.attrSet("decoding", "async");
    token.attrSet("referrerpolicy", "no-referrer");
  }
  return image(tokens, idx, options, env, self);
};

const renderCache = new Map<string, string>();
const RENDER_CACHE_LIMIT = 50;

export function renderMarkdown(source: string): string {
  const text = String(source ?? "");
  if (!text.trim()) return "";
  const cached = renderCache.get(text);
  if (cached !== undefined) return cached;
  const html = md.render(text);
  if (renderCache.size >= RENDER_CACHE_LIMIT) renderCache.clear();
  renderCache.set(text, html);
  return html;
}

function collectPlainText(tokens: Token[], out: string[]): void {
  for (const token of tokens) {
    switch (token.type) {
      case "text":
      case "code_inline":
      case "fence":
      case "code_block":
        out.push(token.content);
        break;
      case "softbreak":
      case "hardbreak":
        out.push(" ");
        break;
      case "image":
        out.push(token.content);
        break;
      default:
        break;
    }
    if (token.children && token.children.length > 0) collectPlainText(token.children, out);
  }
}

export function markdownToPlainText(source: string): string {
  const text = String(source ?? "");
  if (!text.trim()) return "";
  const out: string[] = [];
  collectPlainText(md.parse(text, {}), out);
  return out.join(" ").replace(/\s+/g, " ").trim();
}

const excerptCache = new Map<string, string>();
const EXCERPT_CACHE_LIMIT = 200;

export function markdownExcerpt(source: string, max = 160): string {
  const key = String(max) + "\u0000" + source;
  const cached = excerptCache.get(key);
  if (cached !== undefined) return cached;
  const plain = markdownToPlainText(source);
  const chars = Array.from(plain);
  const value = chars.length > max ? chars.slice(0, max).join("") + "…" : plain;
  if (excerptCache.size >= EXCERPT_CACHE_LIMIT) excerptCache.clear();
  excerptCache.set(key, value);
  return value;
}
