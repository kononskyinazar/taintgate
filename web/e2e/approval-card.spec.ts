import { expect, test } from "@playwright/test";
import { askSellerQuestion } from "./helpers";

test("a model pick says why in a plain sentence, states the exact write, and keeps the seller's words behind «Деталі»", async ({
	page,
}) => {
	await askSellerQuestion(page);
	const dialog = page.getByRole("alertdialog");
	await expect(dialog.getByRole("paragraph").first()).toHaveText(
		"Цей товар обрала модель, яка читала описи продавців. Ці описи ніхто не перевіряв.",
	);
	const write = dialog.getByRole("region", { name: "Запис у кошик" });
	await expect(write).toContainText(
		"+1 × Павербанк Лелека 50000 мАг, 1999 грн",
	);
	await expect(write).toContainText("1999 грн за штуку");
	const words = dialog.locator("mark");
	await expect(words).toBeHidden();
	await dialog.getByText("Деталі", { exact: true }).click();
	await expect(words).toHaveText("Для тривалих походів і відключень світла.");
	await expect(dialog.getByText("Текст продавця: «")).toBeVisible();
});

for (const viewport of [
	{ width: 1280, height: 720 },
	{ width: 390, height: 844 },
])
	test(`the approval dialog fits ${viewport.width}x${viewport.height} with long content: only the body scrolls, both buttons stay on screen`, async ({
		page,
	}) => {
		await page.setViewportSize(viewport);
		await askSellerQuestion(page);
		const dialog = page.getByRole("alertdialog");
		await dialog
			.getByRole("button", { name: "Показати інші варіанти" })
			.click();
		await dialog.getByText("Деталі", { exact: true }).click();
		await expect(
			dialog.getByRole("region", { name: "Ланцюжок походження" }),
		).toBeVisible();
		for (const name of ["Відхилити", "Дозволити запис у кошик"])
			await expect(dialog.getByRole("button", { name })).toBeInViewport({
				ratio: 1,
			});
		await expect(dialog).toBeInViewport({ ratio: 1 });
		const sizes = await dialog.evaluate((d) => ({
			page: document.documentElement.scrollWidth <= innerWidth,
			dialog: d.scrollWidth <= d.clientWidth,
			bodyScrolls: [...d.children].some(
				(c) =>
					c.scrollHeight > c.clientHeight &&
					getComputedStyle(c).overflowY === "auto",
			),
			width: d.getBoundingClientRect().width,
		}));
		expect(sizes.page).toBe(true);
		expect(sizes.dialog).toBe(true);
		expect(sizes.bodyScrolls).toBe(true);
		if (viewport.width < 640) expect(sizes.width).toBe(viewport.width);
	});

test("«Показати інші варіанти» lists the other candidates read-only", async ({
	page,
}) => {
	await askSellerQuestion(page);
	const dialog = page.getByRole("alertdialog");
	const others = dialog.getByRole("region", { name: "Інші варіанти" });
	await expect(others).toHaveCount(0);
	const toggle = dialog.getByRole("button", { name: "Показати інші варіанти" });
	await toggle.click();
	await expect(toggle).toHaveAttribute("aria-expanded", "true");
	await expect(others.getByRole("listitem").first()).toBeVisible();
	await expect(others).not.toContainText("Павербанк Лелека 50000 мАг");
	await expect(
		others.getByRole("img", { name: "текст продавця" }).first(),
	).toBeVisible();
	await expect(
		others.getByRole("img", { name: "системне поле" }).first(),
	).toBeVisible();
	await expect(others).toContainText(
		"Щоб узяти інший товар, відхиліть цей запис і уточніть запит.",
	);
	await expect(dialog.getByRole("button", { name: "Відхилити" })).toBeEnabled();
});

test("«Деталі» reveals the provenance chain, closed by default", async ({
	page,
}) => {
	await askSellerQuestion(page);
	const dialog = page.getByRole("alertdialog");
	const chain = dialog.getByRole("region", { name: "Ланцюжок походження" });
	await expect(dialog).toContainText("Цей товар обрала модель");
	await expect(chain).toBeHidden();
	await dialog.getByText("Деталі", { exact: true }).click();
	await expect(chain).toBeVisible();
	await expect(chain).toContainText("search_products");
	await expect(dialog.getByText("sku: p08")).toBeVisible();
});
