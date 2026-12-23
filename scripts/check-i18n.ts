
import fs from "node:fs";
import path from "node:path";
import ts from "typescript";
import { parse as parseSfc } from "@vue/compiler-sfc";
import { parse as parseTemplate } from "@vue/compiler-dom";
import { sharedEnglishMessages } from "../src/shared/i18n.en.ts";
import { webEnglishMessages } from "../src/web/i18n/messages.ts";
import { publicEnglishMessages } from "../src/public/i18n/messages.ts";

const HAN = /\p{Script=Han}/u;
const PLACEHOLDER = /\{([A-Za-z0-9_]+)\}/g;
const root = path.resolve(import.meta.dirname, "..");
const srcRoot = path.join(root, "src");

type KeyUse = { key: string; file: string; line: number; app: "web" | "public" | "shared" };
const keyUses: KeyUse[] = [];
const problems: string[] = [];

function rel(p: string) { return path.relative(root, p).replace(/\\/g, "/"); }
function isI18nInfra(file: string): boolean {
  const p = rel(file);
  return p.startsWith("src/web/i18n/") || p.startsWith("src/public/i18n/") || p === "src/shared/i18n.ts" || p === "src/shared/i18n.en.ts" || p.endsWith(".en.ts");
}
function appForFile(file: string): KeyUse["app"] {
  const p = rel(file);
  if (p === "src/web/components/ui/LocaleToggle.vue") return "shared";
  if (p.startsWith("src/public/")) return "public";
  if (p.startsWith("src/shared/")) return "shared";
  return "web";
}

function isInsideTKeyArg(node: ts.Node): boolean {
  const parent = node.parent;
  return Boolean(
    parent &&
    ts.isCallExpression(parent) &&
    ts.isIdentifier(parent.expression) &&
    parent.expression.text === "t" &&
    parent.arguments[0] === node,
  );
}

function hasHanInTemplateExpression(node: ts.TemplateExpression): boolean {
  return [node.head.text, ...node.templateSpans.map((span) => span.literal.text)].some((x) => HAN.test(x));
}

function scanTs(code: string, file: string, baseLine: number, where: string) {
  const sf = ts.createSourceFile(file + ".ts", code, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const app = appForFile(file);
  function addProblem(node: ts.Node, msg: string) {
    const line = baseLine + sf.getLineAndCharacterOfPosition(node.getStart(sf)).line;
    problems.push(rel(file) + ":" + line + " [" + where + "] " + msg);
  }
  function visit(node: ts.Node) {
    if (ts.isCallExpression(node) && ts.isIdentifier(node.expression) && node.expression.text === "t") {
      const arg = node.arguments[0];
      if (!arg || !(ts.isStringLiteral(arg) || ts.isNoSubstitutionTemplateLiteral(arg))) {
        addProblem(node, "t() key must be a string literal");
      } else {
        keyUses.push({ key: arg.text, file: rel(file), line: baseLine + sf.getLineAndCharacterOfPosition(node.getStart(sf)).line, app });
      }
    }
    if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) {
      if (HAN.test(node.text) && !isInsideTKeyArg(node)) {
        addProblem(node, "hardcoded Chinese string: " + JSON.stringify(node.text.slice(0, 80)));
      }
      return;
    }
    if (ts.isTemplateExpression(node)) {
      if (hasHanInTemplateExpression(node)) addProblem(node, "Chinese inside template expression: " + JSON.stringify(node.getText(sf).slice(0, 80)));
      for (const span of node.templateSpans) visit(span.expression);
      return;
    }
    ts.forEachChild(node, visit);
  }
  visit(sf);
}

function scanTemplateExpr(code: string, file: string, absOffset: number, tplContent: string, tplBaseLine: number, kind: string) {
  if (!HAN.test(code) && !code.includes("t(")) return;
  const sf = ts.createSourceFile("expr.ts", "(" + code + ")", ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const app = appForFile(file);
  const startLine = tplBaseLine + tplContent.slice(0, absOffset).split(/\r?\n/).length - 1;
  function addProblem(node: ts.Node, msg: string) {
    const line = startLine + sf.getLineAndCharacterOfPosition(node.getStart(sf)).line;
    problems.push(rel(file) + ":" + line + " [" + kind + "] " + msg);
  }
  function visit(node: ts.Node) {
    if (ts.isCallExpression(node) && ts.isIdentifier(node.expression) && node.expression.text === "t") {
      const arg = node.arguments[0];
      if (!arg || !(ts.isStringLiteral(arg) || ts.isNoSubstitutionTemplateLiteral(arg))) {
        addProblem(node, "t() key must be a string literal");
      } else {
        keyUses.push({ key: arg.text, file: rel(file), line: startLine + sf.getLineAndCharacterOfPosition(node.getStart(sf)).line, app });
      }
    }
    if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) {
      if (HAN.test(node.text) && !isInsideTKeyArg(node)) {
        addProblem(node, "hardcoded Chinese string in template expression: " + JSON.stringify(node.text.slice(0, 80)));
      }
      return;
    }
    if (ts.isTemplateExpression(node)) {
      if (hasHanInTemplateExpression(node)) addProblem(node, "Chinese inside template expression");
      for (const span of node.templateSpans) visit(span.expression);
      return;
    }
    ts.forEachChild(node, visit);
  }
  visit(sf);
}

const files: string[] = [];
function walk(dir: string) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p);
    else if (/\.(vue|ts|html)$/.test(e.name)) files.push(p);
  }
}
walk(srcRoot);

let scannedFiles = 0;
for (const file of files) {
  if (isI18nInfra(file)) continue;
  scannedFiles++;
  const raw = fs.readFileSync(file, "utf8");
  if (file.endsWith(".vue")) {
    const { descriptor } = parseSfc(raw, { filename: file });
    for (const block of [descriptor.script, descriptor.scriptSetup]) {
      if (block) scanTs(block.content, file, block.loc.start.line, block === descriptor.scriptSetup ? "script-setup" : "script");
    }
    if (descriptor.template) {
      const tpl = descriptor.template;
      const tplBaseLine = tpl.loc.start.line;
      const ast = parseTemplate(tpl.content, { comments: false });
      function walkNode(node: any) {
        if (!node) return;
        if (node.type === 0) { node.children?.forEach(walkNode); return; }
        if (node.type === 2) {
          if (HAN.test(node.content)) {
            const line = tplBaseLine + tpl.content.slice(0, node.loc.start.offset).split(/\r?\n/).length - 1;
            problems.push(rel(file) + ":" + line + " [template-text] hardcoded Chinese text: " + JSON.stringify(node.content.trim().slice(0, 80)));
          }
          return;
        }
        if (node.type === 5 && node.content) {
          scanTemplateExpr(node.content.content, file, node.content.loc.start.offset, tpl.content, tplBaseLine, "interpolation");
          return;
        }
        if (node.type === 1) {
          for (const p of node.props || []) {
            if (p.type === 6 && p.value && HAN.test(p.value.content)) {
              const line = tplBaseLine + tpl.content.slice(0, p.loc.start.offset).split(/\r?\n/).length - 1;
              problems.push(rel(file) + ":" + line + " [template-attr] hardcoded Chinese attribute " + p.name + ": " + JSON.stringify(p.value.content.slice(0, 80)));
            } else if (p.type === 7 && p.exp) {
              scanTemplateExpr(p.exp.content, file, p.exp.loc.start.offset, tpl.content, tplBaseLine, "directive-" + p.name);
            }
          }
          node.children?.forEach(walkNode);
          return;
        }
        if (node.type === 8) {
          for (const c of node.children || []) if (typeof c !== "string") walkNode(c);
        }
      }
      walkNode(ast);
    }
    for (const style of descriptor.styles) {
      if (/content\s*:\s*["'][^"']*\p{Script=Han}/u.test(style.content)) {
        problems.push(rel(file) + " [style] Chinese in CSS content");
      }
    }
  } else if (file.endsWith(".ts")) {
    scanTs(raw, file, 1, "ts");
  } else if (file.endsWith(".html")) {
    // Static HTML keeps Chinese as the default (zh) bootstrap title/description; English is applied at runtime.
    const stripped = raw
      .replace(/<!--[\s\S]*?-->/g, "")
      .replace(/<script[\s\S]*?<\/script>/gi, "");
    stripped.split(/\r?\n/).forEach((line, i) => {
      if (/<(title|meta\b)/i.test(line)) return;
      if (HAN.test(line)) problems.push(rel(file) + ":" + (i + 1) + " [html] hardcoded Chinese: " + JSON.stringify(line.trim().slice(0, 100)));
    });
  }
}

const sharedMap: Record<string, string> = sharedEnglishMessages;
const webMap: Record<string, string> = webEnglishMessages;
const publicMap: Record<string, string> = publicEnglishMessages;

function checkMap(label: string, map: Record<string, string>) {
  for (const [key, value] of Object.entries(map)) {
    if (typeof value !== "string" || !value.trim()) {
      problems.push("dictionary " + label + ": empty translation for " + JSON.stringify(key));
      continue;
    }
    if (HAN.test(value)) {
      problems.push("dictionary " + label + ": Chinese left in English translation for " + JSON.stringify(key) + ": " + JSON.stringify(value));
    }
    const keyVars = new Set([...key.matchAll(PLACEHOLDER)].map((m) => m[1]));
    const isPlural = keyVars.has("count") && value.includes("|");
    const forms = isPlural ? value.split("|") : [value];
    if (isPlural && forms.length !== 2) {
      problems.push("dictionary " + label + ": plural must have 2 forms for " + JSON.stringify(key));
    }
    for (const form of forms) {
      const formVars = new Set([...form.matchAll(PLACEHOLDER)].map((m) => m[1]));
      for (const v of keyVars) {
        if (!formVars.has(v)) problems.push("dictionary " + label + ": missing placeholder {" + v + "} for " + JSON.stringify(key));
      }
      for (const v of formVars) {
        if (!keyVars.has(v)) problems.push("dictionary " + label + ": extra placeholder {" + v + "} for " + JSON.stringify(key));
      }
    }
  }
}
checkMap("shared", sharedMap);
checkMap("web", webMap);
checkMap("public", publicMap);

// detect duplicate keys across maps with conflicting values
for (const [aName, a] of [["shared", sharedMap], ["web", webMap], ["public", publicMap]] as const) {
  for (const [bName, b] of [["shared", sharedMap], ["web", webMap], ["public", publicMap]] as const) {
    if (aName >= bName) continue;
    for (const key of Object.keys(a)) {
      if (key in b && a[key] !== b[key]) {
        problems.push("dictionary conflict for " + JSON.stringify(key) + " between " + aName + " and " + bName);
      }
    }
  }
}

const mergedWeb = { ...sharedMap, ...webMap };
const mergedPublic = { ...sharedMap, ...publicMap };
const uniqueKeys = new Map<string, KeyUse[]>();
for (const use of keyUses) {
  const list = uniqueKeys.get(use.key) ?? [];
  list.push(use);
  uniqueKeys.set(use.key, list);
}
let missingWeb = 0, missingPublic = 0, missingShared = 0;
const missingKeys = new Set<string>();
for (const [key, uses] of uniqueKeys) {
  const appSet = new Set(uses.map((u) => u.app));
  if (appSet.has("shared") && !(key in sharedMap)) {
    missingShared++;
    missingKeys.add(key);
    problems.push("missing shared translation for " + JSON.stringify(key) + " (" + uses[0].file + ":" + uses[0].line + ")");
  }
  if (appSet.has("web") && !(key in mergedWeb)) {
    missingWeb++;
    missingKeys.add(key);
    problems.push("missing admin translation for " + JSON.stringify(key) + " (" + uses.filter(u=>u.app==="web")[0].file + ":" + uses.filter(u=>u.app==="web")[0].line + ")");
  }
  if (appSet.has("public") && !(key in mergedPublic)) {
    missingPublic++;
    missingKeys.add(key);
    problems.push("missing public translation for " + JSON.stringify(key) + " (" + uses.filter(u=>u.app==="public")[0].file + ":" + uses.filter(u=>u.app==="public")[0].line + ")");
  }
}


// ---------- 后端 Rust 文案与词库校验 ----------
type BackendEntry = { zh: string; en: string };
const backendFile = path.join(root, "server", "i18n_messages.json");
let backendEntries: BackendEntry[] = [];
try {
  backendEntries = JSON.parse(fs.readFileSync(backendFile, "utf8")) as BackendEntry[];
} catch {
  problems.push("cannot read server/i18n_messages.json");
}
const backendMap = new Map<string, string>();
for (const entry of backendEntries) {
  if (!entry || typeof entry.zh !== "string" || typeof entry.en !== "string" || !entry.zh || !entry.en.trim()) {
    problems.push("server/i18n_messages.json contains an empty entry");
    continue;
  }
  if (backendMap.has(entry.zh)) problems.push("duplicate backend translation key: " + JSON.stringify(entry.zh));
  backendMap.set(entry.zh, entry.en);
  if (HAN.test(entry.en)) {
    problems.push("backend dictionary: Chinese left in English translation for " + JSON.stringify(entry.zh));
  }
  const zTokens = entry.zh.match(/\{[^{}]+\}/g) || [];
  const eTokens = entry.en.match(/\{[^{}]+\}/g) || [];
  if (zTokens.join("|") !== eTokens.join("|")) {
    problems.push("backend dictionary placeholder mismatch for " + JSON.stringify(entry.zh) + ": [" + zTokens.join(",") + "] -> [" + eTokens.join(",") + "]");
  }
}

function unescapeRustLiteral(literal: string): string {
  let s = literal;
  if (s.startsWith("b\"")) s = s.slice(1);
  const rawMatch = /^r(#*)"/.exec(s);
  if (rawMatch) {
    const hashes = rawMatch[1];
    return s.slice(rawMatch[0].length, s.length - (1 + hashes.length));
  }
  if (s.startsWith("\"")) s = s.slice(1, -1);
  let out = "";
  for (let i = 0; i < s.length; i++) {
    if (s[i] !== "\\") { out += s[i]; continue; }
    const c = s[++i];
    if (c === "n") out += "\n";
    else if (c === "r") out += "\r";
    else if (c === "t") out += "\t";
    else if (c === "\"") out += "\"";
    else if (c === "\\") out += "\\";
    else if (c === "u" && s[i + 1] === "{") {
      const end = s.indexOf("}", i + 2);
      const code = parseInt(s.slice(i + 2, end), 16);
      out += String.fromCodePoint(code);
      i = end;
    } else out += c;
  }
  return out.replace(/\{\{/g, "{").replace(/\}\}/g, "}");
}

type RustTok = { type: "str" | "punct" | "ident" | "other"; value: string; line: number };
function lexRust(source: string): RustTok[] {
  const tokens: RustTok[] = [];
  let i = 0, line = 1;
  const n = source.length;
  while (i < n) {
    const c = source[i], d = source[i + 1];
    if (c === "\n") { line++; i++; continue; }
    if (c === " " || c === "\t" || c === "\r") { i++; continue; }
    if (c === "/" && d === "/") { while (i < n && source[i] !== "\n") i++; continue; }
    if (c === "/" && d === "*") {
      i += 2; let depth = 1;
      while (i < n && depth > 0) {
        if (source[i] === "/" && source[i + 1] === "*") { depth++; i += 2; }
        else if (source[i] === "*" && source[i + 1] === "/") { depth--; i += 2; }
        else { if (source[i] === "\n") line++; i++; }
      }
      continue;
    }
    if (c === "r" && (d === "\"" || d === "#" || d === "b") && !/[A-Za-z0-9_]/.test(source[i - 1] || "")) {
      let j = i + 1;
      if (source[j] === "b") j++;
      let hashes = 0;
      while (source[j] === "#") { hashes++; j++; }
      if (source[j] === "\"") {
        const start = i; const startLine = line; j++;
        const close = "\"" + "#".repeat(hashes);
        while (j < n && !source.startsWith(close, j)) { if (source[j] === "\n") line++; j++; }
        j += 1 + hashes;
        tokens.push({ type: "str", value: source.slice(start, Math.min(j, start + 800)), line: startLine });
        i = j; continue;
      }
    }
    if (c === "b" && d === "\"") {
      const start = i; const startLine = line; i += 2;
      while (i < n) { if (source[i] === "\\") i += 2; else if (source[i] === "\"") { i++; break; } else { if (source[i] === "\n") line++; i++; } }
      tokens.push({ type: "str", value: source.slice(start, i), line: startLine });
      continue;
    }
    if (c === "\"") {
      const start = i; const startLine = line; i++;
      while (i < n) { if (source[i] === "\\") i += 2; else if (source[i] === "\"") { i++; break; } else { if (source[i] === "\n") line++; i++; } }
      tokens.push({ type: "str", value: source.slice(start, i), line: startLine });
      continue;
    }
    if (c === "'") {
      if (source[i + 1] === "\\") {
        let j = i + 2; while (j < n && source[j] !== "'" && j - i < 10) j++;
        if (source[j] === "'") { i = j + 1; continue; }
      } else if (i + 2 < n && source[i + 2] === "'") { i += 3; continue; }
      i++; continue;
    }
    if (/[A-Za-z_]/.test(c)) {
      let j = i + 1; while (j < n && /[A-Za-z0-9_]/.test(source[j])) j++;
      tokens.push({ type: "ident", value: source.slice(i, j), line });
      i = j; continue;
    }
    if ("{}()[]#".includes(c)) { tokens.push({ type: "punct", value: c, line }); i++; continue; }
    tokens.push({ type: "other", value: c, line });
    i++;
  }
  return tokens;
}

const rustFiles: string[] = [];
function walkRust(dir: string) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, entry.name);
    if (entry.isDirectory()) walkRust(p);
    else if (entry.name.endsWith(".rs")) rustFiles.push(p);
  }
}
walkRust(path.join(root, "server"));
let rustLiteralCount = 0;
let rustMissing = 0;
for (const file of rustFiles) {
  if (rel(file) === "server/i18n.rs") continue;
  const source = fs.readFileSync(file, "utf8");
  const tokens = lexRust(source);
  const skip = new Uint8Array(tokens.length);
  for (let i = 0; i < tokens.length; i++) {
    if ((tokens[i].value !== "mod" && tokens[i].value !== "fn") || tokens[i].type !== "ident") continue;
    let isTestCfg = false;
    for (let k = i - 1; k >= Math.max(0, i - 12); k--) {
      if (tokens[k].value !== "]") continue;
      let j = k - 1;
      while (j >= 0 && tokens[j].value !== "[") j--;
      if (j > 0 && tokens[j - 1].value === "#") {
        const attr = tokens.slice(j + 1, k).map((tok) => tok.value).join("");
        if (attr.includes("cfg(test)")) { isTestCfg = true; break; }
      }
    }
    if (!isTestCfg) continue;
    let open = i + 1;
    while (open < tokens.length && tokens[open].value !== "{") open++;
    if (open >= tokens.length) continue;
    let depth = 0, end = open;
    for (let j = open; j < tokens.length; j++) {
      if (tokens[j].value === "{") depth++;
      else if (tokens[j].value === "}") { depth--; if (depth === 0) { end = j; break; } }
    }
    for (let j = i; j <= end; j++) skip[j] = 1;
  }
  for (let i = 0; i < tokens.length; i++) {
    if (skip[i] || tokens[i].type !== "str" || !HAN.test(tokens[i].value)) continue;
    const normalized = unescapeRustLiteral(tokens[i].value);
    if (!HAN.test(normalized)) continue;
    rustLiteralCount++;
    if (!backendMap.has(normalized)) {
      rustMissing++;
      problems.push("missing backend translation for " + JSON.stringify(normalized) + " (" + rel(file) + ":" + tokens[i].line + ")");
    }
  }
}

const counts = {
  "翻译调用": keyUses.length,
  "唯一文案键": uniqueKeys.size,
  "共享词典条目": Object.keys(sharedMap).length,
  "后台词典条目": Object.keys(webMap).length,
  "公开页词典条目": Object.keys(publicMap).length,
  "缺失翻译": missingKeys.size,
  "后端中文模板": rustLiteralCount,
  "后端词库条目": backendMap.size,
  "后端缺失翻译": rustMissing,
  "校验问题": problems.length,
};
console.log(JSON.stringify(counts, null, 2));
console.log("扫描源码文件:", scannedFiles);
if (problems.length) {
  const max = 120;
  for (const p of problems.slice(0, max)) console.log("ERROR " + p);
  if (problems.length > max) console.log("... and " + (problems.length - max) + " more");
  process.exit(1);
}
console.log("i18n check passed: 0 missing frontend/backend keys, 0 hardcoded Chinese, 0 placeholder mismatches.");
