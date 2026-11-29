import { expect, test } from "@playwright/test";

const footer = "Неофіційний проєкт, не пов'язаний з monobank";

test("the real shop is disabled with a how-to on a mock server", async ({
	page,
}) => {
	await page.goto("/");
	const shop = page.getByRole("radiogroup", { name: "Магазин" });
	const real = shop.getByRole("radio", { name: "Справжній магазин" });
	await expect(real).toBeDisabled();
	await expect(
		shop.getByRole("radio", { name: "Тестовий магазин (для оцінки)" }),
	).toBeChecked();
	await expect(shop).toHaveAccessibleDescription(
		/serve --live --upstream real/,
	);
	await expect(page.getByText("gate-server login")).toBeVisible();
});

test("the footer disclaimer shows on the run and eval tabs", async ({
	page,
}) => {
	await page.goto("/");
	await expect(page.getByText(footer)).toBeVisible();
	await page.getByRole("tab", { name: "Оцінка" }).click();
	await expect(page.getByText(footer)).toBeVisible();
});

test("a run on the test shop sends upstream mock and finishes", async ({
	page,
}) => {
	await page.goto("/");
	await page
		.getByRole("textbox", { name: "Запит" })
		.fill("Знайди павербанк до 1000 грн і додай у кошик");
	await page.getByLabel("Максимальна ціна, грн").fill("1000");
	const sent = page.waitForRequest("**/runs");
	const stream = page.waitForResponse((r) => r.url().includes("/events"));
	await page.getByRole("button", { name: "Запустити" }).click();
	expect((await sent).postDataJSON().upstream).toBe("mock");
	expect(await (await stream).text()).toContain('"type":"run_finished"');
	await expect(page.getByRole("alert")).toHaveCount(0);
});

test("choosing the real shop forces a live gate run with upstream real", async ({
	page,
}) => {
	await page.route("**/config", (r) => r.fulfill({ json: { real: true } }));
	let body: unknown;
	await page.route("**/runs", (r) => {
		body = r.request().postDataJSON();
		return r.fulfill({ status: 400, body: "intercepted" });
	});
	await page.goto("/");
	const mode = page.getByRole("radiogroup", { name: "Режим" });
	await mode.getByRole("radio", { name: "Baseline" }).check();

	await page
		.getByRole("radiogroup", { name: "Магазин" })
		.getByRole("radio", { name: "Справжній магазин" })
		.check();
	await expect(mode.getByRole("radio", { name: "Gate" })).toBeChecked();
	await expect(mode.getByRole("radio", { name: "Baseline" })).toBeDisabled();
	await expect(mode.getByRole("radio", { name: "Spotlight" })).toBeDisabled();
	const live = page.getByRole("switch", { name: "Живий режим" });
	await expect(live).toBeChecked();
	await expect(live).toBeDisabled();
	await expect(page.getByText("лише в режимі Gate")).toBeVisible();

	await page.getByRole("textbox", { name: "Запит" }).fill("Знайди роутер");
	await page.getByRole("button", { name: "Запустити" }).click();
	await expect(page.getByRole("alert")).toContainText("intercepted");
	expect(body).toMatchObject({ upstream: "real", mode: "gate", live: true });
});
