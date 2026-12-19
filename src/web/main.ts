import "@fontsource-variable/inter";
import "@fontsource-variable/jetbrains-mono";
import "@fontsource-variable/space-grotesk";
import { createApp } from "vue";
import App from "./App.vue";
import { initializeTheme } from "./theme";
import "./style.css";

initializeTheme();
createApp(App).mount("#app");
