import { expect, type Page, test } from "@playwright/test";

const debug = "/Users/a b/mono intern/target/debug/gate-server";
const release = "/Users/a b/mono intern/target/release/gate-server";

async function openConnect(page: Page, config: Parameters<Page["route"]>[1]) {
	await page.route("**/config", config);
	await page.goto("/");
	await page.getByRole("tab", { name: "Підключити до Claude" }).click();
	return {
		code: page.getByRole("group", { name: "команду для Claude Code" }),
		desktop: page.getByRole("group", { name: "JSON для Claude Desktop" }),
	};
}

const withBin = (r: Parameters<Parameters<Page["route"]>[1]>[0]) =>
	r.fulfill({ json: { real: false, mcp_command: debug } });

test("the connect tab shows both setups for the release binary of a debug server", async ({
	page,
}) => {
	const { code, desktop } = await openConnect(page, withBin);
	await expect(
		page.getByRole("region", { name: "Підключити до Claude" }),
	).toBeVisible();
	await expect(
		page.getByRole("heading", { name: "Перед початком" }),
	).toBeVisible();
	await expect(code.locator("pre")).toHaveText(
		`claude mcp add taintgate -- '${release}' mcp --live --upstream real`,
	);
	expect(
		JSON.parse((await desktop.locator("pre").textContent()) ?? ""),
	).toEqual({
		mcpServers: {
			taintgate: {
				command: release,
				args: ["mcp", "--live", "--upstream", "real"],
			},
		},
	});
	await expect(page.getByText("Шлях до gate-server невідомий")).toHaveCount(0);
});

test("the test shop drops the live flags from both snippets", async ({
	page,
}) => {
	const { code, desktop } = await openConnect(page, withBin);
	await page
		.getByRole("checkbox", { name: "Тестовий магазин (без витрат)" })
		.check();
	await expect(code.locator("pre")).toHaveText(
		`claude mcp add taintgate -- '${release}' mcp`,
	);
	expect(
		JSON.parse((await desktop.locator("pre").textContent()) ?? "").mcpServers
			.taintgate,
	).toEqual({ command: release, args: ["mcp"] });
});

test("a failing /config shows the placeholder path and a note to replace it", async ({
	page,
}) => {
	const { code } = await openConnect(page, (r) => r.fulfill({ status: 500 }));
	await expect(code.locator("pre")).toContainText(
		"'/шлях/до/mono intern/target/release/gate-server' mcp --live",
	);
	await expect(page.getByText("Шлях до gate-server невідомий")).toBeVisible();
});

test("copy puts the snippet on the clipboard and confirms; a refusal says so", async ({
	page,
}) => {
	await page.addInitScript(() => {
		const w = window as unknown as { copied: string[]; refuse: boolean };
		w.copied = [];
		Object.defineProperty(navigator, "clipboard", {
			value: {
				writeText: async (t: string) => {
					if (w.refuse) throw new Error("denied");
					w.copied.push(t);
				},
			},
		});
	});
	const { code, desktop } = await openConnect(page, withBin);
	await code
		.getByRole("button", { name: "Копіювати команду для Claude Code" })
		.click();
	await expect(code.getByRole("status")).toHaveText("Скопійовано");
	expect(await page.evaluate("window.copied")).toEqual([
		`claude mcp add taintgate -- '${release}' mcp --live --upstream real`,
	]);

	await page.evaluate("window.refuse = true");
	await desktop
		.getByRole("button", { name: "Копіювати JSON для Claude Desktop" })
		.click();
	await expect(desktop.getByRole("status")).toContainText(
		"Не вдалося скопіювати",
	);
});

test("the connect tab fits 390 px without sideways scroll", async ({
	page,
}) => {
	await page.setViewportSize({ width: 390, height: 844 });
	await openConnect(page, withBin);
	await expect(
		page.getByRole("heading", { name: "Claude Desktop" }),
	).toBeVisible();
	expect(
		await page.evaluate(
			() => document.documentElement.scrollWidth <= innerWidth,
		),
	).toBe(true);
});
