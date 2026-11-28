import { defineConfig } from "@playwright/test";

export default defineConfig({
	testDir: "e2e",
	use: { baseURL: "http://127.0.0.1:5173" },
	webServer: [
		{
			command: "cargo run -q -p gate-server -- serve",
			cwd: "..",
			url: "http://127.0.0.1:8080/eval",
			timeout: 180_000,
			reuseExistingServer: !process.env.CI,
		},
		{
			command: "pnpm dev --host 127.0.0.1 --port 5173 --strictPort",
			url: "http://127.0.0.1:5173",
			reuseExistingServer: !process.env.CI,
		},
	],
});
