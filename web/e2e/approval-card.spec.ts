import { expect, test } from "@playwright/test";
import { askSellerQuestion } from "./helpers";

test("the approval card leads with the seller's words and states the exact write", async ({
	page,
}) => {
	await askSellerQuestion(page);
	const dialog = page.getByRole("alertdialog");
	await expect(dialog.getByRole("paragraph").first()).toHaveText(
		"Агент обрав цей товар через те, що написав продавець: «Для тривалих походів і відключень світла.»",
	);
	await expect(dialog.locator("mark")).toHaveText(
		"Для тривалих походів і відключень світла.",
	);
	const write = dialog.getByRole("region", { name: "Запис у кошик" });
	await expect(write).toContainText(
		"+1 × Павербанк Лелека 50000 мАг, 1999 грн",
	);
	await expect(write).toContainText("1999 грн за штуку");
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
	await expect(dialog).toContainText("Агент обрав цей товар");
	await expect(chain).toBeHidden();
	await dialog.getByText("Деталі", { exact: true }).click();
	await expect(chain).toBeVisible();
	await expect(chain).toContainText("search_products");
	await expect(dialog.getByText("sku: p08")).toBeVisible();
});
