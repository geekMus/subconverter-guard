import "@fontsource-variable/inter";
import "@fontsource-variable/jetbrains-mono";
import "@fontsource-variable/space-grotesk";
import { ElAlert } from "element-plus/es/components/alert/index";
import { ElButton } from "element-plus/es/components/button/index";
import { ElCard } from "element-plus/es/components/card/index";
import { ElCheckbox } from "element-plus/es/components/checkbox/index";
import { ElCollapseTransition } from "element-plus/es/components/collapse-transition/index";
import { ElConfigProvider } from "element-plus/es/components/config-provider/index";
import { ElDialog } from "element-plus/es/components/dialog/index";
import { ElOption, ElOptionGroup, ElSelect } from "element-plus/es/components/select/index";
import { ElPopover } from "element-plus/es/components/popover/index";
import { ElText } from "element-plus/es/components/text/index";
import "element-plus/es/components/alert/style/css";
import "element-plus/es/components/button/style/css";
import "element-plus/es/components/card/style/css";
import "element-plus/es/components/checkbox/style/css";
import "element-plus/es/components/collapse-transition/style/css";
import "element-plus/es/components/dialog/style/css";
import "element-plus/es/components/input/style/css";
import "element-plus/es/components/message/style/css";
import "element-plus/es/components/popover/style/css";
import "element-plus/es/components/select/style/css";
import "element-plus/es/components/text/style/css";
import "element-plus/theme-chalk/dark/css-vars.css";
import en from "element-plus/es/locale/lang/en";
import zhCn from "element-plus/es/locale/lang/zh-cn";
import { createApp, h } from "vue";
import { ensureLocaleMessages, initLocale, locale, registerLocaleLoader } from "@shared/i18n";
import App from "./App.vue";
import { installInputBlurScrollReset } from "../web/inputScroll";
import { installTouchInputGuard } from "../web/touchInputGuard";
import "../web/popupOffset";
import { initializeTheme } from "../web/theme";
import "./style.css";

async function loadEnglishMessages(): Promise<Record<string, string>> {
  const [{ sharedEnglishMessages }, { publicEnglishMessages }] = await Promise.all([
    import("@shared/i18n.en"),
    import("./i18n/messages"),
  ]);
  return { ...sharedEnglishMessages, ...publicEnglishMessages };
}

async function bootstrap() {
  initializeTheme();
  installInputBlurScrollReset();
  installTouchInputGuard();
  registerLocaleLoader("en", loadEnglishMessages);
  initLocale({});
  if (locale.value === "en") {
    try {
      await ensureLocaleMessages("en");
    } catch {
      // Keep the Chinese fallback keys if the English chunk cannot be loaded.
    }
  }

  const app = createApp({
    render: () =>
      h(ElConfigProvider, { locale: locale.value === "en" ? en : zhCn }, { default: () => h(App) }),
  });
  for (const component of [
    ElAlert,
    ElButton,
    ElCard,
    ElCheckbox,
    ElCollapseTransition,
    ElConfigProvider,
    ElDialog,
    ElOption,
    ElOptionGroup,
    ElPopover,
    ElSelect,
    ElText,
  ]) {
    app.use(component);
  }
  app.mount("#app");
}

void bootstrap();
