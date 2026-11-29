import { expect, test } from "@playwright/test";
import { powerbank, realCart, realShop } from "./helpers";

test("the test shop's cart shows the written line with title, seller and qty", async ({
	page,
}) => {
	await powerbank(page);
	const cart = page.getByRole("region", { name: "Кошик" });
	await expect(cart).toContainText("Павербанк Вишенька 5000 мАг");
	await expect(cart).toContainText("Вигадана крамниця «Кобза»");
	await expect(cart).toContainText("1 × 249 грн");
});

test("the real shop's cart shows each line and the totals", async ({
	page,
}) => {
	const cart = await realShop(page, (r) => r.fulfill({ json: realCart }));
	await expect(cart).toContainText("Синтетичний роутер Альфа");
	await expect(cart).toContainText("Тестовий продавець");
	await expect(cart).toContainText("2 × 1650 1500 грн");
	await expect(cart.locator("s")).toHaveText("1650");
	await expect(cart).toContainText("Знижка−300 грн");
	await expect(cart).toContainText("Разом3000 грн");
});

test("the real cart is read again when the window regains focus", async ({
	page,
}) => {
	let reads = 0;
	const cart = await realShop(page, (r) => {
		reads++;
		return r.fulfill({ json: realCart });
	});
	await expect(cart).toContainText("Синтетичний роутер Альфа");
	const before = reads;
	await page.evaluate(() => window.dispatchEvent(new Event("focus")));
	await expect.poll(() => reads).toBe(before + 1);
});

test("a failed cart read shows an alert that retries", async ({ page }) => {
	let fail = true;
	const cart = await realShop(page, (r) =>
		fail ? r.fulfill({ status: 502 }) : r.fulfill({ json: realCart }),
	);
	const alert = cart.getByRole("alert");
	await expect(alert).toContainText("Не вдалося прочитати кошик", {
		timeout: 15_000,
	});
	fail = false;
	await alert.getByRole("button", { name: "Спробувати ще раз" }).click();
	await expect(cart).toContainText("Синтетичний роутер Альфа");
	await expect(alert).toHaveCount(0);
});
