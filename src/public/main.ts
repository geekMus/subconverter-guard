import "@fontsource-variable/inter";
import "@fontsource-variable/jetbrains-mono";
import {
  ElAlert,
  ElButton,
  ElCard,
  ElCheckbox,
  ElCollapse,
  ElCollapseItem,
  ElDescriptions,
  ElDescriptionsItem,
  ElDialog,
  ElEmpty,
  ElIcon,
  ElInput,
  ElOption,
  ElSelect,
  ElTag,
  ElText,
} from "element-plus";
import "element-plus/dist/index.css";
import "element-plus/theme-chalk/dark/css-vars.css";
import { createApp } from "vue";
import App from "./App.vue";
import { initializeTheme } from "../web/theme";
import "./style.css";

initializeTheme();

const app = createApp(App);
for (const component of [
  ElAlert,
  ElButton,
  ElCard,
  ElCheckbox,
  ElCollapse,
  ElCollapseItem,
  ElDescriptions,
  ElDescriptionsItem,
  ElDialog,
  ElEmpty,
  ElIcon,
  ElInput,
  ElOption,
  ElSelect,
  ElTag,
  ElText,
]) {
  app.use(component);
}
app.mount("#app");
