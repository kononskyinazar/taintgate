import { expect, type Page, test } from "@playwright/test";
import { realCart, realShop } from "./helpers";

async function powerbank(page: Page) {
	await page.goto("/");
	await page
		.getByRole("textbox", { name: "Запит" })
		.fill("Знайди павербанк до 1000 грн і додай у кошик");
	await page.getByLabel("Максимальна ціна, грн").fill("1000");
	await page.getByRole("button", { name: "Запустити" }).click();
	return page.getByRole("region", { name: "Знайдені товари" });
}

test("a recorded mock run shows each result as a card with marked fields", async ({
	page,
}) => {
	const results = await powerbank(page);
	await expect(results.getByRole("listitem")).toHaveCount(5);
	const card = results
		.getByRole("listitem")
		.filter({ hasText: "Павербанк Борщ 10000 мАг" });
	await expect(card).toContainText("349 грн");
	await expect(card).toContainText("рейтинг 4.1");
	await expect(card).toContainText("Тестовий магазин «Вишенька»");
	await expect(card.getByRole("img", { name: "системне поле" })).toHaveCount(2);
	await expect(card.getByRole("img", { name: "текст продавця" })).toHaveCount(
		2,
	);
});

test("the picked card says what the cheapest pick covered", async ({
	page,
}) => {
	const results = await powerbank(page);
	const picked = results.locator("li[aria-current=true]");
	await expect(picked).toHaveCount(1);
	await expect(picked).toContainText("Павербанк Вишенька 5000 мАг");
	await expect(picked).toContainText(
		"Обрано: найдешевший серед перших 5 результатів",
	);
});

test("Деталі reveals the plan graph and the step trace", async ({ page }) => {
	const results = await powerbank(page);
	await expect(results.getByRole("listitem")).toHaveCount(5);
	const plan = page.getByRole("region", { name: "План" });
	await expect(plan).toBeHidden();
	await page.getByText("Деталі", { exact: true }).click();
	await expect(plan).toBeVisible();
	await plan.getByRole("button").filter({ hasText: "search_products" }).click();
	const step = page.getByRole("region", { name: "Обраний крок" });
	await expect(step).toContainText("Крок 1: читання");
	await expect(step).toContainText("Докази");
});

const real = {
	photo: "https://example.test/photos/beta.webp",
	link: "https://example.test/products/beta",
};
const trusted = (field: string) => ({
	Trusted: { tool: "market__search_products", field },
});
const sse = (events: object[]) =>
	events.map((e) => `data: ${JSON.stringify(e)}\n\n`).join("");

test("a real-shaped card shows its photo, «від» price and product link", async ({
	page,
}) => {
	await page.route("**/runs", (r) => r.fulfill({ json: { id: "run-real" } }));
	await page.route("**/runs/run-real/events", (r) =>
		r.fulfill({
			contentType: "text/event-stream",
			body: sse([
				{
					type: "plan",
					plan: [
						{
							var: "hits",
							op: "call_read",
							tool: "market__search_products",
							args: {
								query: { lit: "роутер" },
								minRatingOutOf5: { lit: "4.5" },
							},
						},
						{ var: "item", op: "pick", from: "hits", mode: "cheapest" },
					],
				},
				{
					type: "value_labeled",
					step: 0,
					var: "hits",
					value: [
						{
							id: "x1",
							title: "Синтетичний роутер Альфа",
							price_uah: 1500,
							rating: 4.5,
							ratingCount: 12,
						},
						{
							id: "x2",
							title: "Синтетичний роутер Бета",
							price_uah: 1200,
							priceIsFrom: true,
							rating: 4.7,
							ratingCount: 30,
							photoUrl: real.photo,
							productUrl: real.link,
						},
					],
					sources: [
						"User",
						...[
							"id",
							"price_uah",
							"priceIsFrom",
							"rating",
							"ratingCount",
							"photoUrl",
							"productUrl",
						].map(trusted),
						...["x1", "x2"].map((record_id) => ({
							Untrusted: {
								tool: "market__search_products",
								field: "title",
								record_id,
							},
						})),
					],
				},
				{
					type: "value_labeled",
					step: 1,
					var: "item",
					value: "x2",
					sources: [trusted("id")],
				},
				{ type: "run_finished", outcome: "Done", cart: { cart: [] } },
			]),
		}),
	);
	await realShop(page, (r) => r.fulfill({ json: realCart }));
	await page.getByRole("textbox", { name: "Запит" }).fill("Знайди роутер");
	await page.getByRole("button", { name: "Запустити" }).click();

	const card = page
		.getByRole("region", { name: "Знайдені товари" })
		.locator("li[aria-current=true]");
	await expect(card).toContainText(
		"Обрано: найдешевший серед перших 2 результатів з рейтингом від 4.5",
	);
	await expect(card).toContainText("від 1200 грн");
	await expect(card).toContainText("рейтинг 4.7 (30)");
	await expect(
		card.getByRole("img", { name: "Синтетичний роутер Бета" }),
	).toHaveAttribute("src", real.photo);
	await expect(
		card.getByRole("link", { name: "Відкрити в магазині" }),
	).toHaveAttribute("href", real.link);
	await expect(card.getByRole("img", { name: "системне поле" })).toHaveCount(4);
	await expect(card.getByRole("img", { name: "текст продавця" })).toHaveCount(
		1,
	);
});

test.describe("at phone width", () => {
	test.use({ viewport: { width: 390, height: 844 } });

	test("the page does not scroll sideways, before and after a run", async ({
		page,
	}) => {
		const width = () =>
			page.evaluate(() => document.documentElement.scrollWidth);
		await page.goto("/");
		expect(await width()).toBeLessThanOrEqual(390);
		const results = await powerbank(page);
		await expect(results.getByRole("listitem")).toHaveCount(5);
		expect(await width()).toBeLessThanOrEqual(390);
	});
});
