import "@fontsource-variable/inter";
import "@fontsource-variable/jetbrains-mono";
import ElementPlus from "element-plus";
import zhCn from "element-plus/es/locale/lang/zh-cn";
import "element-plus/dist/index.css";
import "element-plus/theme-chalk/dark/css-vars.css";
import { createApp } from "vue";
import App from "./App.vue";
import { initializeTheme } from "./theme";
import "./style.css";
import "./element.css";
import "./responsive.css";

initializeTheme();
createApp(App).use(ElementPlus, { locale: zhCn }).mount("#app");
