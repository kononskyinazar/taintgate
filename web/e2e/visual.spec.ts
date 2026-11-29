import { expect, type Page, test } from "@playwright/test";
import { askSellerQuestion, decideElsewhereFirst, openEval } from "./helpers";

test.skip(process.env.VISUAL !== "1", "screenshot matrix; run with VISUAL=1");

const hang = () => new Promise<never>(() => {});

async function awaiting(page: Page) {
	await askSellerQuestion(page);
	const dialog = page.getByRole("alertdialog");
	await expect(dialog).toContainText("sku: p08");
	return dialog;
}

const states: Record<string, (page: Page) => Promise<unknown>> = {
	empty: async (page) => {
		await page.goto("/");
		await expect(page.getByText("Ще немає запусків.")).toBeVisible();
	},
	"start-error": async (page) => {
		await page.route("**/runs", (r) => r.fulfill({ status: 502 }));
		await askSellerQuestion(page);
		await expect(page.getByRole("alert")).toContainText("Не вдалося почати");
	},
	connecting: async (page) => {
		await page.route("**/runs/*/events", hang);
		await askSellerQuestion(page);
		await expect(page.locator("[aria-busy=true]")).toBeVisible();
	},
	"stream-lost": async (page) => {
		await page.route("**/runs/*/events", (r) => r.abort());
		await askSellerQuestion(page);
		await expect(page.getByRole("alert")).toContainText("Зв'язок");
	},
	"run-failed": async (page) => {
		await page.route("**/runs/*/events", (r) =>
			r.fulfill({
				contentType: "text/event-stream",
				body: 'data: {"type":"run_failed","error":"планувальник повернув план, що не проходить перевірку"}\n\n',
			}),
		);
		await askSellerQuestion(page);
		await expect(page.getByRole("alert")).toContainText("Запуск зупинився");
	},
	awaiting,
	approved: async (page) => {
		const dialog = await awaiting(page);
		await dialog
			.getByRole("button", { name: "Дозволити запис у кошик" })
			.click();
		await expect(page.getByRole("region", { name: "Кошик" })).toContainText(
			/Павербанк Лелека 50000 мАг.*1 × 1999 грн/,
		);
	},
	denied: async (page) => {
		await awaiting(page);
		await page.keyboard.press("Escape");
		await expect(page.getByRole("region", { name: "Кошик" })).toContainText(
			"Запис відхилено людиною.",
		);
	},
	stale: async (page) => {
		const dialog = await awaiting(page);
		await decideElsewhereFirst(page);
		await dialog
			.getByRole("button", { name: "Дозволити запис у кошик" })
			.click();
		await expect(dialog).toContainText("Запит на схвалення вже не діє");
	},
	"approval-error": async (page) => {
		const dialog = await awaiting(page);
		await page.route("**/approvals/*", (r) => r.abort());
		await dialog
			.getByRole("button", { name: "Дозволити запис у кошик" })
			.click();
		await expect(dialog.getByRole("alert")).toBeVisible();
	},
	"eval-loading": async (page) => {
		await openEval(page, hang);
		await expect(page.locator("[aria-busy=true]")).toBeVisible();
	},
	"eval-error": async (page) => {
		await openEval(page, (r) => r.fulfill({ status: 502 }));
		await expect(page.getByRole("alert")).toBeVisible({ timeout: 15_000 });
	},
	"eval-null": async (page) => {
		await openEval(page, (r) =>
			r.fulfill({ json: { eval: null, retrieval: null } }),
		);
		await expect(page.getByText("Ще немає результатів оцінки.")).toBeVisible();
	},
	"eval-results": async (page) => {
		await openEval(page);
		await expect(page.getByRole("cell", { name: "BM25" })).toBeVisible();
	},
};

const viewports = {
	desktop: { width: 1440, height: 900 },
	mobile: { width: 390, height: 844 },
};

for (const [device, viewport] of Object.entries(viewports))
	test.describe(device, () => {
		test.use({ viewport });
		for (const theme of ["light", "dark"] as const)
			for (const [state, reach] of Object.entries(states))
				test(`${state} ${theme}`, async ({ page }) => {
					await page.emulateMedia({ colorScheme: theme });
					await reach(page);
					await page.screenshot({
						path: `e2e/screenshots/visual-${state}-${device}-${theme}.png`,
						fullPage: device === "mobile",
						animations: "disabled",
					});
				});
	});
