import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

const api = "http://127.0.0.1:8080";

export default defineConfig({
	plugins: [react(), tailwindcss()],
	resolve: { tsconfigPaths: true },
	// Playwright owns e2e/; vitest would load its specs and fail on test().
	test: { include: ["src/**/*.test.ts"] },
	server: {
		proxy: {
			"/runs": api,
			"/approvals": api,
			"/eval": api,
			"/config": api,
			"/cart": api,
			"/checkout": api,
			"/pending": api,
		},
	},
});
