// 公告编辑器只需要 Markdown 基础语法；代码块语言高亮由公开页渲染器统一处理。
// 这个空实现替换 @codemirror/language-data，避免为 130+ 种语言生成动态 chunk。
export const languages: unknown[] = [];
