import { expect, type Page, test } from "@playwright/test";
import { askSellerQuestion, decideElsewhereFirst } from "./helpers";

async function start(page: Page) {
	await askSellerQuestion(page);
	const dialog = page.getByRole("alertdialog");
	await expect(dialog).toBeVisible();
	return dialog;
}

test("Відхилити is focused first and the dialog shows what the write would do", async ({
	page,
}) => {
	const dialog = await start(page);
	await expect(dialog.getByRole("button", { name: "Відхилити" })).toBeFocused();
	await expect(dialog).toContainText("sku: p08");
	await expect(dialog).toContainText(
		"+1 × Павербанк Лелека 50000 мАг, 1999 грн",
	);
});

test("approve commits p08 to the cart", async ({ page }) => {
	const dialog = await start(page);
	await dialog.getByRole("button", { name: "Дозволити запис у кошик" }).click();
	await expect(dialog).toBeHidden();
	await expect(page.getByRole("region", { name: "Кошик" })).toContainText(
		/Павербанк Лелека 50000 мАг.*1 × 1999 грн/,
	);
});

test("Escape denies and the cart stays empty", async ({ page }) => {
	const dialog = await start(page);
	await page.keyboard.press("Escape");
	await expect(dialog).toBeHidden();
	const cart = page.getByRole("region", { name: "Кошик" });
	await expect(cart).toContainText("Запис відхилено людиною.");
	await expect(cart).toContainText("Кошик порожній.");
	await expect(cart).toContainText("Звідки значення");
});

test("a second decision on the same id shows the stale state", async ({
	page,
}) => {
	const dialog = await start(page);
	await decideElsewhereFirst(page);
	await dialog.getByRole("button", { name: "Дозволити запис у кошик" }).click();
	await expect(dialog).toContainText("Запит на схвалення вже не діє");
	await dialog.getByRole("button", { name: "Закрити" }).click();
	await expect(dialog).toBeHidden();
});

test("a decision that edits the args is rejected and the shown write commits", async ({
	page,
}) => {
	const dialog = await start(page);
	let edited = 0;
	await page.route("**/approvals/*", async (route) => {
		const res = await page.request.post(route.request().url(), {
			data: { decision: "approve", args: { sku: "p08", qty: "5" } },
		});
		edited = res.status();
		await route.continue();
	});
	await dialog.getByRole("button", { name: "Дозволити запис у кошик" }).click();
	await expect(dialog).toBeHidden();
	expect(edited).toBe(422);
	await expect(page.getByRole("region", { name: "Кошик" })).toContainText(
		/Павербанк Лелека 50000 мАг.*1 × 1999 грн/,
	);
});

test("a lost approval request says the outcome is unknown", async ({
	page,
}) => {
	const dialog = await start(page);
	await page.route("**/approvals/*", (r) => r.abort());
	await dialog.getByRole("button", { name: "Дозволити запис у кошик" }).click();
	await expect(dialog.getByRole("alert")).toContainText(
		"Сервер не підтвердив рішення",
	);
});
