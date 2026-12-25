import "@fontsource-variable/inter";
import "@fontsource-variable/jetbrains-mono";
import { ElAlert } from "element-plus/es/components/alert/index";
import { ElButton } from "element-plus/es/components/button/index";
import { ElCheckbox } from "element-plus/es/components/checkbox/index";
import { ElConfigProvider } from "element-plus/es/components/config-provider/index";
import { ElDialog } from "element-plus/es/components/dialog/index";
import { ElDropdown, ElDropdownItem, ElDropdownMenu } from "element-plus/es/components/dropdown/index";
import { ElEmpty } from "element-plus/es/components/empty/index";
import { ElIcon } from "element-plus/es/components/icon/index";
import { ElInput } from "element-plus/es/components/input/index";
import { ElInputNumber } from "element-plus/es/components/input-number/index";
import { ElLoading } from "element-plus/es/components/loading/index";
import { ElPagination } from "element-plus/es/components/pagination/index";
import { ElPopover } from "element-plus/es/components/popover/index";
import { ElSegmented } from "element-plus/es/components/segmented/index";
import { ElOption, ElSelect } from "element-plus/es/components/select/index";
import { ElSkeleton } from "element-plus/es/components/skeleton/index";
import { ElSwitch } from "element-plus/es/components/switch/index";
import { ElTable, ElTableColumn } from "element-plus/es/components/table/index";
import { ElTag } from "element-plus/es/components/tag/index";
import { ElUpload } from "element-plus/es/components/upload/index";
import en from "element-plus/es/locale/lang/en";
import zhCn from "element-plus/es/locale/lang/zh-cn";
import "element-plus/es/components/alert/style/css";
import "element-plus/es/components/button/style/css";
import "element-plus/es/components/checkbox/style/css";
import "element-plus/es/components/dialog/style/css";
import "element-plus/es/components/dropdown/style/css";
import "element-plus/es/components/empty/style/css";
import "element-plus/es/components/icon/style/css";
import "element-plus/es/components/input/style/css";
import "element-plus/es/components/input-number/style/css";
import "element-plus/es/components/loading/style/css";
import "element-plus/es/components/message/style/css";
import "element-plus/es/components/pagination/style/css";
import "element-plus/es/components/popover/style/css";
import "element-plus/es/components/segmented/style/css";
import "element-plus/es/components/select/style/css";
import "element-plus/es/components/skeleton/style/css";
import "element-plus/es/components/switch/style/css";
import "element-plus/es/components/table/style/css";
import "element-plus/es/components/tag/style/css";
import "element-plus/es/components/upload/style/css";
import "element-plus/theme-chalk/dark/css-vars.css";
import { createApp, h } from "vue";
import { ensureLocaleMessages, initLocale, locale, registerLocaleLoader } from "@shared/i18n";
import App from "./App.vue";
import { applyDocumentBranding } from "./branding";
import { installInputBlurScrollReset } from "./inputScroll";
import { installTouchInputGuard } from "./touchInputGuard";
import "./popupOffset";
import { initializeTheme } from "./theme";
import "./style.css";
import "./element.css";
import "./responsive.css";
import "./clarity.css";
import "./nav.css";

async function loadEnglishMessages(): Promise<Record<string, string>> {
  const [{ sharedEnglishMessages }, { webEnglishMessages }] = await Promise.all([
    import("@shared/i18n.en"),
    import("./i18n/messages"),
  ]);
  return { ...sharedEnglishMessages, ...webEnglishMessages };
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
  applyDocumentBranding();

  const app = createApp({
    render: () =>
      h(ElConfigProvider, { locale: locale.value === "en" ? en : zhCn }, { default: () => h(App) }),
  });
  for (const component of [
    ElAlert,
    ElButton,
    ElCheckbox,
    ElPopover,
    ElConfigProvider,
    ElDialog,
    ElDropdown,
    ElDropdownItem,
    ElDropdownMenu,
    ElEmpty,
    ElIcon,
    ElInput,
    ElInputNumber,
    ElOption,
    ElPagination,
    ElSegmented,
    ElSelect,
    ElSkeleton,
    ElSwitch,
    ElTable,
    ElTableColumn,
    ElTag,
    ElUpload,
  ]) {
    app.use(component);
  }
  app.use(ElLoading);
  app.mount("#app");
}

void bootstrap();
