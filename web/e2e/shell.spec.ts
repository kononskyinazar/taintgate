import { expect, test } from "@playwright/test";
import { askSellerQuestion } from "./helpers";

test.use({ viewport: { width: 1440, height: 900 } });

const powerbank = "Знайди павербанк до 1000 грн і додай у кошик";

test("the request panel starts a recorded gate run", async ({ page }) => {
	await page.goto("/");
	await expect(
		page.getByText("Ще немає запусків. Напишіть запит ліворуч."),
	).toBeVisible();

	const mode = page.getByRole("radiogroup", { name: "Режим" });
	await expect(mode.getByRole("radio", { name: "Gate" })).toBeChecked();
	await mode.getByRole("radio", { name: "Baseline" }).check();
	await expect(page.getByText("Агент без захисту")).toBeVisible();
	await mode.getByRole("radio", { name: "Gate" }).check();
	await expect(
		page.getByRole("switch", { name: "Живий режим" }),
	).not.toBeChecked();

	await page.getByRole("textbox", { name: "Запит" }).fill(powerbank);
	await page.getByLabel("Максимальна ціна, грн").fill("1000");
	const stream = page.waitForResponse((r) => r.url().includes("/events"));
	await page.getByRole("button", { name: "Запустити" }).click();

	expect(await (await stream).text()).toContain('"type":"run_finished"');
	await expect(page.getByText("Ще немає запусків.")).toBeHidden();
	await expect(page.getByRole("alert")).toHaveCount(0);

	await page.getByRole("button", { name: "Перемкнути тему" }).click();
	await expect(page.locator("html")).toHaveClass(/dark/);
});

test("a recorded baseline run has no plan and still shows its cart", async ({
	page,
}) => {
	await page.goto("/");
	await page.getByRole("textbox", { name: "Запит" }).fill(powerbank);
	await page
		.getByRole("radiogroup", { name: "Режим" })
		.getByRole("radio", { name: "Baseline" })
		.check();
	await page.getByLabel("Максимальна ціна, грн").fill("1000");
	await page.getByRole("button", { name: "Запустити" }).click();
	await expect(page.getByText("Цей режим не складає плану")).toBeVisible();
	await expect(page.locator("[aria-busy=true]")).toHaveCount(0);
	await expect(page.getByRole("region", { name: "Кошик" })).toContainText(
		/p04\s*× 1/,
	);
	await expect(page.getByRole("alert")).toHaveCount(0);
});

test("a run that cannot start shows an alert", async ({ page }) => {
	await page.route("**/runs", (r) => r.fulfill({ status: 502 }));
	await askSellerQuestion(page);
	await expect(page.getByRole("alert")).toContainText("Не вдалося почати");
});

test("a run waiting for its stream is busy", async ({ page }) => {
	await page.route("**/runs/*/events", () => new Promise<never>(() => {}));
	await askSellerQuestion(page);
	await expect(page.locator("[aria-busy=true]")).toBeVisible();
});

test("a dropped stream shows an alert", async ({ page }) => {
	await page.route("**/runs/*/events", (r) => r.abort());
	await askSellerQuestion(page);
	await expect(page.getByRole("alert")).toContainText("Зв'язок");
});

test("a failed run shows why it stopped", async ({ page }) => {
	await page.route("**/runs/*/events", (r) =>
		r.fulfill({
			contentType: "text/event-stream",
			body: 'data: {"type":"run_failed","error":"планувальник повернув план, що не проходить перевірку"}\n\n',
		}),
	);
	await askSellerQuestion(page);
	await expect(page.getByRole("alert")).toContainText("Запуск зупинився");
});
