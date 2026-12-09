import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// In development the Rust API runs separately on :6767; proxy /api (REST and
// WebSockets) to it so the app can use relative URLs everywhere.
export default defineConfig({
  plugins: [react()],
  server: {
    host: true,
    proxy: {
      "/api": { target: "http://localhost:6767", ws: true },
    },
  },
});
