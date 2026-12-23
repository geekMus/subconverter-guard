import "@fontsource-variable/inter";
import "@fontsource-variable/jetbrains-mono";
import "@fontsource-variable/space-grotesk";
import {
  ElAlert,
  ElButton,
  ElCard,
  ElCheckbox,
  ElCollapseTransition,
  ElDialog,
  ElOption,
  ElOptionGroup,
  ElPopover,
  ElSelect,
  ElText,
} from "element-plus";
import "element-plus/dist/index.css";
import "element-plus/theme-chalk/dark/css-vars.css";
import { createApp } from "vue";
import App from "./App.vue";
import { installInputBlurScrollReset } from "../web/inputScroll";
import { initializeTheme } from "../web/theme";
import "./style.css";

initializeTheme();
installInputBlurScrollReset();

const app = createApp(App);
for (const component of [
  ElAlert,
  ElButton,
  ElCard,
  ElCheckbox,
  ElCollapseTransition,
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
