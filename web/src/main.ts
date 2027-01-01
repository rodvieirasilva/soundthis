import "./style.css";
import { initTelemetry } from "./services/telemetry";
import { SoundThisApp } from "./ui/app";

window.addEventListener("DOMContentLoaded", () => {
  void initTelemetry();
  const app = new SoundThisApp();
  app.init();
});
