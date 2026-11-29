import { expect, type Locator, test } from "@playwright/test";
import { askSellerQuestion, openEval, powerbank } from "./helpers";

const font = (l: Locator) => l.evaluate((e) => getComputedStyle(e).fontFamily);
const unclipped = (l: Locator) =>
	l.evaluate(
		(e) => e.scrollWidth <= e.clientWidth && e.scrollHeight <= e.clientHeight,
	);

test("prices in product lines use the body font; ids stay monospace", async ({
	page,
}) => {
	const results = await powerbank(page);
	const card = results.locator("li[aria-current=true]");
	expect(await font(card.getByText("249 грн"))).toMatch(/^"?e-Ukraine/);
	expect(
		await font(
			page.getByRole("region", { name: "Кошик" }).getByText("1 × 249 грн"),
		),
	).toMatch(/^"?e-Ukraine/);

	await askSellerQuestion(page);
	const dialog = page.getByRole("alertdialog");
	expect(await font(dialog.getByText("1999 грн за штуку"))).toMatch(
		/^"?e-Ukraine/,
	);
	await dialog.getByText("Деталі", { exact: true }).click();
	expect(await font(dialog.getByText("sku: p08"))).toMatch(/JetBrains Mono/);
	const chain = dialog.getByRole("region", { name: "Ланцюжок походження" });
	expect(await font(chain.getByText("search_products"))).toMatch(
		/JetBrains Mono/,
	);
	expect(await font(chain.getByText("від планувальника"))).toMatch(
		/^"?e-Ukraine/,
	);
});

test("at 390 px the other candidates show their whole titles", async ({
	page,
}) => {
	await page.setViewportSize({ width: 390, height: 844 });
	await askSellerQuestion(page);
	const dialog = page.getByRole("alertdialog");
	await dialog.getByRole("button", { name: "Показати інші варіанти" }).click();
	const titles = dialog
		.getByRole("region", { name: "Інші варіанти" })
		.getByRole("listitem")
		.locator(".line-clamp-2");
	await expect(titles.first()).toContainText(
		"Чохол для телефона Борщ, силікон",
	);
	for (const t of await titles.all()) expect(await unclipped(t)).toBe(true);
});

test("result cards show the whole seller name", async ({ page }) => {
	const results = await powerbank(page);
	const seller = results.getByText("Тестовий магазин «Борщ-Тех»");
	await expect(seller).toBeVisible();
	expect(await unclipped(seller)).toBe(true);
});

test("each provenance step keeps its detail on one line under the label", async ({
	page,
}) => {
	await askSellerQuestion(page);
	const dialog = page.getByRole("alertdialog");
	await dialog.getByText("Деталі", { exact: true }).click();
	const row = dialog.getByRole("listitem").filter({ hasText: "слова пошуку" });
	const detail = row.getByText("від планувальника");
	const [d, r] = [await detail.boundingBox(), await row.boundingBox()];
	expect(d && r && d.y > r.y + 4).toBe(true);
	expect(d && d.height < 20).toBe(true);
});

test("on a phone, starting a run brings the results into view", async ({
	page,
}) => {
	await page.setViewportSize({ width: 390, height: 844 });
	const results = await powerbank(page);
	await expect(results.getByRole("listitem").first()).toBeInViewport();
});

test("the eval metrics keep each mode's note to two lines", async ({
	page,
}) => {
	await openEval(page);
	const note = page
		.getByText("симульований рецензент, що знає правильну відповідь")
		.first();
	const box = await note.boundingBox();
	const line = await note.evaluate((e) =>
		Number.parseFloat(getComputedStyle(e).lineHeight),
	);
	expect(box && box.height <= 2 * line + 1).toBe(true);
});
