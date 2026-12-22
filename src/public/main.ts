import "@fontsource-variable/inter";
import "@fontsource-variable/jetbrains-mono";
import { createApp } from "vue";
import App from "./App.vue";
import { initializeTheme } from "../web/theme";
import "./style.css";

initializeTheme();
createApp(App).mount("#app");
