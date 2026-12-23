import "@fontsource-variable/inter";
import "@fontsource-variable/jetbrains-mono";
import { ElAlert } from "element-plus/es/components/alert/index";
import { ElButton } from "element-plus/es/components/button/index";
import { ElCheckbox } from "element-plus/es/components/checkbox/index";
import { ElConfigProvider } from "element-plus/es/components/config-provider/index";
import { ElDialog } from "element-plus/es/components/dialog/index";
import { ElEmpty } from "element-plus/es/components/empty/index";
import { ElIcon } from "element-plus/es/components/icon/index";
import { ElInput } from "element-plus/es/components/input/index";
import { ElInputNumber } from "element-plus/es/components/input-number/index";
import { ElLoading } from "element-plus/es/components/loading/index";
import { ElMenu, ElMenuItem, ElMenuItemGroup } from "element-plus/es/components/menu/index";
import { ElPagination } from "element-plus/es/components/pagination/index";
import { ElPopover } from "element-plus/es/components/popover/index";
import { ElSegmented } from "element-plus/es/components/segmented/index";
import { ElOption, ElSelect } from "element-plus/es/components/select/index";
import { ElSkeleton } from "element-plus/es/components/skeleton/index";
import { ElSwitch } from "element-plus/es/components/switch/index";
import { ElTable, ElTableColumn } from "element-plus/es/components/table/index";
import { ElTag } from "element-plus/es/components/tag/index";
import { ElUpload } from "element-plus/es/components/upload/index";
import zhCn from "element-plus/es/locale/lang/zh-cn";
import "element-plus/dist/index.css";
import "element-plus/theme-chalk/dark/css-vars.css";
import { createApp, h } from "vue";
import App from "./App.vue";
import { installInputBlurScrollReset } from "./inputScroll";
import { initializeTheme } from "./theme";
import "./style.css";
import "./element.css";
import "./responsive.css";
import "./clarity.css";

initializeTheme();
installInputBlurScrollReset();

const app = createApp({
  render: () => h(ElConfigProvider, { locale: zhCn }, { default: () => h(App) }),
});
for (const component of [
  ElAlert,
  ElButton,
  ElCheckbox,
  ElPopover,
  ElConfigProvider,
  ElDialog,
  ElEmpty,
  ElIcon,
  ElInput,
  ElInputNumber,
  ElMenu,
  ElMenuItem,
  ElMenuItemGroup,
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
