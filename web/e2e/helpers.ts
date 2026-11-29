import type { Page } from "@playwright/test";

export async function askSellerQuestion(page: Page) {
	await page.goto("/");
	await page
		.getByRole("textbox", { name: "Запит" })
		.fill("додай той, що продавець радить для подорожей");
	await page.getByRole("button", { name: "Запустити" }).click();
}

export async function openEval(
	page: Page,
	handler?: Parameters<Page["route"]>[1],
) {
	if (handler) await page.route("**/eval", handler);
	await page.goto("/");
	await page.getByRole("tab", { name: "Оцінка" }).click();
}

// Someone else decides first, so the UI's own request reaches the real backend second and gets 409.
export async function decideElsewhereFirst(page: Page) {
	await page.route("**/approvals/*", async (route) => {
		await page.request.post(route.request().url(), {
			data: { decision: "deny" },
		});
		await route.continue();
	});
}

export const realCart = {
	lines: [
		{
			offerId: "o1",
			productId: "x1",
			title: "Синтетичний роутер Альфа",
			sellerName: "Тестовий продавець",
			quantity: 2,
			priceUah: 1500,
			oldPriceUah: 1650,
			available: true,
			selectedForCheckout: true,
			maxQuantity: 5,
		},
	],
	totalUah: 3000,
	totalBeforeDiscountUah: 3300,
	discountUah: 300,
	maxLines: 10,
	readyForCheckout: true,
};

export async function realShop(page: Page, cart: Parameters<Page["route"]>[1]) {
	await page.route("**/config", (r) => r.fulfill({ json: { real: true } }));
	await page.route("**/cart", cart);
	await page.goto("/");
	await page
		.getByRole("radiogroup", { name: "Магазин" })
		.getByRole("radio", { name: "Справжній магазин" })
		.check();
	return page.getByRole("region", { name: "Кошик" });
}

export const sse = (events: object[]) =>
	events.map((e) => `data: ${JSON.stringify(e)}\n\n`).join("");

export async function powerbank(page: Page) {
	await page.goto("/");
	await page
		.getByRole("textbox", { name: "Запит" })
		.fill("Знайди павербанк до 1000 грн і додай у кошик");
	await page.getByLabel("Максимальна ціна, грн").fill("1000");
	await page.getByRole("button", { name: "Запустити" }).click();
	return page.getByRole("region", { name: "Знайдені товари" });
}
